//! Mensagens entre o núcleo e o `ida-broker` (ADR 0011). Sem I/O.
//!
//! Quadro: `u32` tamanho do corpo + corpo. Corpo: `u16` versão, `u8` tipo e
//! os campos. Tudo é validado na leitura; qualquer inconsistência é erro.

use std::fmt;
use std::io::{self, Read, Write};

pub use ida_ntfs::usn::Change;

pub const VERSION: u16 = 1;
/// Maior quadro aceito (o índice de C: tem ~50 MB).
pub const MAX_FRAME: u32 = 512 * 1024 * 1024;
/// Maior texto aceito num campo (mensagens de erro, sistema de arquivos).
const MAX_TEXT: usize = 4096;

/// Contadores da varredura, como em `ida_scan::ScanCounters`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub access_denied: u64,
    pub reparse_skipped: u64,
    pub other_errors: u64,
    pub corrupt_records: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorCode {
    NeedsElevation = 1,
    Unsupported = 2,
    Io = 3,
    BadRequest = 4,
    Internal = 5,
    /// O diário não cobre mais o intervalo pedido: é preciso analisar de novo.
    Stale = 6,
}

impl ErrorCode {
    fn from_u8(v: u8) -> Option<Self> {
        Some(match v {
            1 => ErrorCode::NeedsElevation,
            2 => ErrorCode::Unsupported,
            3 => ErrorCode::Io,
            4 => ErrorCode::BadRequest,
            5 => ErrorCode::Internal,
            6 => ErrorCode::Stale,
            _ => return None,
        })
    }
}

/// Do núcleo para o auxiliar.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToBroker {
    /// Ler a MFT da unidade (só a letra, A–Z: nada de caminhos).
    ReadMft {
        volume: char,
    },
    /// Alterações na unidade desde a posição salva do diário.
    ReadUsn {
        volume: char,
        journal_id: u64,
        next_usn: i64,
    },
    Bye,
    /// Limpar o repositório de componentes do Windows (`DISM
    /// /StartComponentCleanup`, ADR 0015 e 0017). Sem nenhum dado: o auxiliar
    /// sabe sozinho o que rodar, de onde e com que argumentos.
    CleanComponents,
}

/// Do auxiliar para o núcleo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToCore {
    /// Primeira mensagem: prova que o auxiliar recebeu o segredo da sessão.
    Hello {
        secret: [u8; 16],
    },
    Mft {
        filesystem: Option<String>,
        elapsed_ms: u64,
        counters: Counters,
        /// Índice no formato `ida_index::Index::encode`.
        index: Vec<u8>,
    },
    Usn {
        journal_id: u64,
        first_usn: i64,
        next_usn: i64,
        changes: Vec<Change>,
    },
    Error {
        code: ErrorCode,
        message: String,
    },
    /// A limpeza terminou; `restart`: o Windows pede reiniciar para concluir.
    Cleaned {
        restart: bool,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProtocolError {
    Truncated,
    TooLarge,
    Version(u16),
    UnknownKind(u8),
    Invalid(&'static str),
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ProtocolError::Truncated => f.write_str("mensagem truncada"),
            ProtocolError::TooLarge => f.write_str("mensagem grande demais"),
            ProtocolError::Version(v) => write!(f, "versão {v} do protocolo não suportada"),
            ProtocolError::UnknownKind(k) => write!(f, "tipo de mensagem desconhecido ({k})"),
            ProtocolError::Invalid(m) => write!(f, "mensagem inválida: {m}"),
        }
    }
}

impl std::error::Error for ProtocolError {}

struct Cur<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Cur<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], ProtocolError> {
        let end = self.p.checked_add(n).ok_or(ProtocolError::Truncated)?;
        let s = self.b.get(self.p..end).ok_or(ProtocolError::Truncated)?;
        self.p = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, ProtocolError> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, ProtocolError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, ProtocolError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, ProtocolError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn text(&mut self) -> Result<String, ProtocolError> {
        let n = self.u32()? as usize;
        if n > MAX_TEXT {
            return Err(ProtocolError::Invalid("texto longo demais"));
        }
        std::str::from_utf8(self.take(n)?)
            .map(str::to_owned)
            .map_err(|_| ProtocolError::Invalid("texto com UTF-8 inválido"))
    }
    fn end(&self) -> Result<(), ProtocolError> {
        if self.p == self.b.len() {
            Ok(())
        } else {
            Err(ProtocolError::Invalid("bytes sobrando"))
        }
    }
}

fn volume(c: &mut Cur<'_>) -> Result<char, ProtocolError> {
    let l = c.u8()?;
    if !l.is_ascii_uppercase() {
        return Err(ProtocolError::Invalid("unidade precisa ser uma letra A-Z"));
    }
    Ok(char::from(l))
}

const CHANGE_CREATED: u8 = 1;
const CHANGE_DELETED: u8 = 2;
const CHANGE_RENAMED: u8 = 4;
const CHANGE_DATA: u8 = 8;

fn head(kind: u8) -> Vec<u8> {
    let mut v = VERSION.to_le_bytes().to_vec();
    v.push(kind);
    v
}

fn put_text(v: &mut Vec<u8>, s: &str) {
    let s = if s.len() > MAX_TEXT {
        let mut end = MAX_TEXT;
        while !s.is_char_boundary(end) {
            end -= 1;
        }
        &s[..end]
    } else {
        s
    };
    v.extend_from_slice(&(s.len() as u32).to_le_bytes());
    v.extend_from_slice(s.as_bytes());
}

fn open(b: &[u8]) -> Result<(Cur<'_>, u8), ProtocolError> {
    let mut c = Cur { b, p: 0 };
    let v = c.u16()?;
    if v != VERSION {
        return Err(ProtocolError::Version(v));
    }
    let k = c.u8()?;
    Ok((c, k))
}

impl ToBroker {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            ToBroker::ReadMft { volume } => {
                let mut v = head(1);
                v.push(*volume as u8);
                v
            }
            ToBroker::Bye => head(2),
            ToBroker::ReadUsn {
                volume,
                journal_id,
                next_usn,
            } => {
                let mut v = head(3);
                v.push(*volume as u8);
                v.extend_from_slice(&journal_id.to_le_bytes());
                v.extend_from_slice(&next_usn.to_le_bytes());
                v
            }
            ToBroker::CleanComponents => head(4),
        }
    }

    pub fn decode(b: &[u8]) -> Result<Self, ProtocolError> {
        let (mut c, k) = open(b)?;
        let m = match k {
            1 => ToBroker::ReadMft {
                volume: volume(&mut c)?,
            },
            2 => ToBroker::Bye,
            3 => ToBroker::ReadUsn {
                volume: volume(&mut c)?,
                journal_id: c.u64()?,
                next_usn: c.u64()? as i64,
            },
            4 => ToBroker::CleanComponents,
            k => return Err(ProtocolError::UnknownKind(k)),
        };
        c.end()?;
        Ok(m)
    }
}

impl ToCore {
    pub fn encode(&self) -> Vec<u8> {
        match self {
            ToCore::Hello { secret } => {
                let mut v = head(1);
                v.extend_from_slice(secret);
                v
            }
            ToCore::Mft {
                filesystem,
                elapsed_ms,
                counters,
                index,
            } => {
                let mut v = head(2);
                put_text(&mut v, filesystem.as_deref().unwrap_or(""));
                v.extend_from_slice(&elapsed_ms.to_le_bytes());
                for x in [
                    counters.access_denied,
                    counters.reparse_skipped,
                    counters.other_errors,
                    counters.corrupt_records,
                ] {
                    v.extend_from_slice(&x.to_le_bytes());
                }
                v.extend_from_slice(index);
                v
            }
            ToCore::Usn {
                journal_id,
                first_usn,
                next_usn,
                changes,
            } => {
                let mut v = head(4);
                v.extend_from_slice(&journal_id.to_le_bytes());
                v.extend_from_slice(&first_usn.to_le_bytes());
                v.extend_from_slice(&next_usn.to_le_bytes());
                v.extend_from_slice(&(changes.len() as u32).to_le_bytes());
                for ch in changes {
                    v.extend_from_slice(&ch.file.to_le_bytes());
                    v.extend_from_slice(&ch.parent.to_le_bytes());
                    v.extend_from_slice(&ch.last_usn.to_le_bytes());
                    let flags = [
                        (ch.created, CHANGE_CREATED),
                        (ch.deleted, CHANGE_DELETED),
                        (ch.renamed, CHANGE_RENAMED),
                        (ch.data_changed, CHANGE_DATA),
                    ]
                    .iter()
                    .filter(|(on, _)| *on)
                    .fold(0u8, |acc, (_, bit)| acc | bit);
                    v.push(flags);
                    put_text(&mut v, &ch.name);
                }
                v
            }
            ToCore::Error { code, message } => {
                let mut v = head(3);
                v.push(*code as u8);
                put_text(&mut v, message);
                v
            }
            ToCore::Cleaned { restart } => {
                let mut v = head(5);
                v.push(u8::from(*restart));
                v
            }
        }
    }

    pub fn decode(b: &[u8]) -> Result<Self, ProtocolError> {
        let (mut c, k) = open(b)?;
        let m = match k {
            1 => ToCore::Hello {
                secret: c.take(16)?.try_into().unwrap(),
            },
            2 => {
                let fs = c.text()?;
                let elapsed_ms = c.u64()?;
                let counters = Counters {
                    access_denied: c.u64()?,
                    reparse_skipped: c.u64()?,
                    other_errors: c.u64()?,
                    corrupt_records: c.u64()?,
                };
                let index = c.take(b.len() - c.p)?.to_vec();
                ToCore::Mft {
                    filesystem: (!fs.is_empty()).then_some(fs),
                    elapsed_ms,
                    counters,
                    index,
                }
            }
            3 => {
                let code = ErrorCode::from_u8(c.u8()?)
                    .ok_or(ProtocolError::Invalid("código de erro desconhecido"))?;
                ToCore::Error {
                    code,
                    message: c.text()?,
                }
            }
            4 => {
                let journal_id = c.u64()?;
                let first_usn = c.u64()? as i64;
                let next_usn = c.u64()? as i64;
                let n = c.u32()? as usize;
                // Cada alteração ocupa pelo menos 45 bytes: limita antes de alocar.
                if n > (b.len() - c.p) / 45 {
                    return Err(ProtocolError::Truncated);
                }
                let mut changes = Vec::with_capacity(n);
                for _ in 0..n {
                    let file = u128::from_le_bytes(c.take(16)?.try_into().unwrap());
                    let parent = u128::from_le_bytes(c.take(16)?.try_into().unwrap());
                    let last_usn = c.u64()? as i64;
                    let f = c.u8()?;
                    if f & !(CHANGE_CREATED | CHANGE_DELETED | CHANGE_RENAMED | CHANGE_DATA) != 0 {
                        return Err(ProtocolError::Invalid("indicadores de alteração"));
                    }
                    changes.push(Change {
                        file,
                        parent,
                        name: c.text()?,
                        created: f & CHANGE_CREATED != 0,
                        deleted: f & CHANGE_DELETED != 0,
                        renamed: f & CHANGE_RENAMED != 0,
                        data_changed: f & CHANGE_DATA != 0,
                        last_usn,
                    });
                }
                ToCore::Usn {
                    journal_id,
                    first_usn,
                    next_usn,
                    changes,
                }
            }
            5 => ToCore::Cleaned {
                restart: match c.u8()? {
                    0 => false,
                    1 => true,
                    _ => return Err(ProtocolError::Invalid("valor booleano inválido")),
                },
            },
            k => return Err(ProtocolError::UnknownKind(k)),
        };
        c.end()?;
        Ok(m)
    }
}

/// Escreve um quadro (tamanho + corpo).
pub fn write_frame(w: &mut impl Write, body: &[u8]) -> io::Result<()> {
    let n = u32::try_from(body.len())
        .ok()
        .filter(|&n| n <= MAX_FRAME)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, ProtocolError::TooLarge))?;
    w.write_all(&n.to_le_bytes())?;
    w.write_all(body)?;
    w.flush()
}

/// Lê um quadro, recusando tamanhos acima de `MAX_FRAME` antes de alocar.
pub fn read_frame(r: &mut impl Read) -> io::Result<Vec<u8>> {
    let mut n = [0u8; 4];
    r.read_exact(&mut n)?;
    let n = u32::from_le_bytes(n);
    if n > MAX_FRAME {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            ProtocolError::TooLarge,
        ));
    }
    let mut body = vec![0u8; n as usize];
    r.read_exact(&mut body)?;
    Ok(body)
}

/// Comparação em tempo constante (o segredo não vaza por tempo de resposta).
pub fn same_secret(a: &[u8; 16], b: &[u8; 16]) -> bool {
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clean_components_carries_nothing_and_rejects_junk() {
        // O pedido não leva dados: qualquer byte a mais é recusado.
        let mut b = ToBroker::CleanComponents.encode();
        assert_eq!(ToBroker::decode(&b), Ok(ToBroker::CleanComponents));
        b.push(0);
        assert!(ToBroker::decode(&b).is_err());
        let mut r = ToCore::Cleaned { restart: false }.encode();
        *r.last_mut().unwrap() = 2;
        assert!(ToCore::decode(&r).is_err());
    }

    #[test]
    fn round_trips() {
        for m in [
            ToBroker::ReadMft { volume: 'C' },
            ToBroker::Bye,
            ToBroker::CleanComponents,
            ToBroker::ReadUsn {
                volume: 'D',
                journal_id: u64::MAX,
                next_usn: -1,
            },
        ] {
            assert_eq!(ToBroker::decode(&m.encode()).unwrap(), m);
        }
        let core = [
            ToCore::Hello { secret: [7; 16] },
            ToCore::Mft {
                filesystem: Some("NTFS".into()),
                elapsed_ms: 760,
                counters: Counters {
                    access_denied: 1,
                    reparse_skipped: 2,
                    other_errors: 3,
                    corrupt_records: 4,
                },
                index: vec![1, 2, 3, 4, 5],
            },
            ToCore::Mft {
                filesystem: None,
                elapsed_ms: 0,
                counters: Counters::default(),
                index: Vec::new(),
            },
            ToCore::Error {
                code: ErrorCode::NeedsElevation,
                message: "exige administrador".into(),
            },
            ToCore::Cleaned { restart: true },
            ToCore::Cleaned { restart: false },
            ToCore::Usn {
                journal_id: 7,
                first_usn: 100,
                next_usn: 900,
                changes: vec![
                    Change {
                        file: (3u128 << 64) | 99,
                        parent: 5,
                        name: "Relatório 🎮.txt".into(),
                        created: true,
                        deleted: false,
                        renamed: true,
                        data_changed: true,
                        last_usn: 850,
                    },
                    Change {
                        file: 12,
                        parent: 5,
                        name: String::new(),
                        created: false,
                        deleted: true,
                        renamed: false,
                        data_changed: false,
                        last_usn: 860,
                    },
                ],
            },
            ToCore::Error {
                code: ErrorCode::Stale,
                message: "diário recriado".into(),
            },
        ];
        for m in core {
            assert_eq!(ToCore::decode(&m.encode()).unwrap(), m);
        }
    }

    #[test]
    fn rejects_bad_messages() {
        // Unidade que não é letra maiúscula: nada de caminhos.
        for l in [b'c', b'1', b'\\', 0] {
            let mut v = ToBroker::ReadMft { volume: 'C' }.encode();
            *v.last_mut().unwrap() = l;
            assert!(ToBroker::decode(&v).is_err(), "{l}");
        }
        let mut v = ToBroker::Bye.encode();
        v[0] = 9;
        assert_eq!(ToBroker::decode(&v), Err(ProtocolError::Version(9)));
        let mut v = ToBroker::Bye.encode();
        v.push(0);
        assert!(ToBroker::decode(&v).is_err(), "bytes sobrando");
        assert_eq!(
            ToBroker::decode(&head(99)),
            Err(ProtocolError::UnknownKind(99))
        );
        assert!(ToCore::decode(&head(1)).is_err(), "hello sem segredo");
        let mut big = head(3);
        big.push(1);
        big.extend_from_slice(&(MAX_TEXT as u32 + 1).to_le_bytes());
        assert!(ToCore::decode(&big).is_err());
    }

    #[test]
    fn frames_round_trip_and_limit() {
        let mut buf = Vec::new();
        write_frame(&mut buf, b"abc").unwrap();
        write_frame(&mut buf, b"").unwrap();
        let mut r = &buf[..];
        assert_eq!(read_frame(&mut r).unwrap(), b"abc");
        assert_eq!(read_frame(&mut r).unwrap(), b"");
        assert!(read_frame(&mut r).is_err(), "fim do fluxo");
        let huge = (MAX_FRAME + 1).to_le_bytes();
        assert!(read_frame(&mut &huge[..]).is_err());
    }

    #[test]
    fn secret_comparison() {
        assert!(same_secret(&[1; 16], &[1; 16]));
        let mut b = [1; 16];
        b[15] = 2;
        assert!(!same_secret(&[1; 16], &b));
    }

    #[test]
    fn random_bytes_never_panic() {
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        for _ in 0..20_000 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let n = (seed % 40) as usize;
            let mut b: Vec<u8> = (0..n).map(|i| (seed >> (i % 8 * 8)) as u8).collect();
            if b.len() >= 2 && seed % 2 == 0 {
                b[0] = 1;
                b[1] = 0;
            }
            let _ = ToBroker::decode(&b);
            let _ = ToCore::decode(&b);
        }
    }
}
