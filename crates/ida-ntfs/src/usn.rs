//! Registros do USN Journal (diário de alterações do NTFS). Sem I/O.
//!
//! O buffer de `FSCTL_READ_USN_JOURNAL` começa com o próximo USN (`i64`) e
//! segue com registros `USN_RECORD_V2` (IDs de 64 bits) ou `USN_RECORD_V3`
//! (IDs de 128 bits). Registros V4 (faixas alteradas, sem nome) são pulados.
//! Entrada inválida produz `Err`, nunca pânico.

use std::collections::HashMap;

use crate::bytes::{u16_at, u32_at, u64_at};
use crate::NtfsError;

/// Motivos (campo `Reason`) usados para resumir as alterações.
pub mod reason {
    pub const DATA_OVERWRITE: u32 = 0x0000_0001;
    pub const DATA_EXTEND: u32 = 0x0000_0002;
    pub const DATA_TRUNCATION: u32 = 0x0000_0004;
    pub const FILE_CREATE: u32 = 0x0000_0100;
    pub const FILE_DELETE: u32 = 0x0000_0200;
    pub const RENAME_OLD_NAME: u32 = 0x0000_1000;
    pub const RENAME_NEW_NAME: u32 = 0x0000_2000;
    pub const CLOSE: u32 = 0x8000_0000;
    /// Qualquer alteração de conteúdo (tamanho pode ter mudado).
    pub const DATA: u32 = DATA_OVERWRITE | DATA_EXTEND | DATA_TRUNCATION;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UsnRecord {
    /// Arquivo (128 bits; em V2, os 64 bits zero-estendidos).
    pub file: u128,
    pub parent: u128,
    pub usn: i64,
    /// FILETIME da alteração.
    pub timestamp: u64,
    pub reason: u32,
    pub attributes: u32,
    /// Nome para exibição (U+FFFD se o original não for Unicode válido).
    pub name: String,
}

fn u128_at(b: &[u8], off: usize) -> Option<u128> {
    Some(u128::from(u64_at(b, off)?) | (u128::from(u64_at(b, off + 8)?) << 64))
}

/// Interpreta a saída de `FSCTL_READ_USN_JOURNAL`: o próximo USN e os registros.
pub fn parse_read_output(buf: &[u8]) -> Result<(i64, Vec<UsnRecord>), NtfsError> {
    let next = u64_at(buf, 0).ok_or(NtfsError::TooShort)? as i64;
    let mut out = Vec::new();
    let mut off = 8usize;
    while off < buf.len() {
        let rest = &buf[off..];
        let len = u32_at(rest, 0).ok_or(NtfsError::TooShort)? as usize;
        // Registros têm no mínimo o cabeçalho e são alinhados a 8 bytes.
        if len < 8 || len % 8 != 0 || len > rest.len() {
            return Err(NtfsError::BadAttribute);
        }
        let r = &rest[..len];
        let major = u16_at(r, 4).ok_or(NtfsError::TooShort)?;
        let fields = match major {
            2 => Some((
                u128::from(u64_at(r, 8).ok_or(NtfsError::TooShort)?),
                u128::from(u64_at(r, 16).ok_or(NtfsError::TooShort)?),
                24usize,
            )),
            3 => Some((
                u128_at(r, 8).ok_or(NtfsError::TooShort)?,
                u128_at(r, 24).ok_or(NtfsError::TooShort)?,
                40usize,
            )),
            4 => None, // faixas alteradas, sem nome: não interessam ao índice
            _ => return Err(NtfsError::BadHeader),
        };
        if let Some((file, parent, base)) = fields {
            let usn = u64_at(r, base).ok_or(NtfsError::TooShort)? as i64;
            let timestamp = u64_at(r, base + 8).ok_or(NtfsError::TooShort)?;
            let reason = u32_at(r, base + 16).ok_or(NtfsError::TooShort)?;
            let attributes = u32_at(r, base + 28).ok_or(NtfsError::TooShort)?;
            let name_len = u16_at(r, base + 32).ok_or(NtfsError::TooShort)? as usize;
            let name_off = u16_at(r, base + 34).ok_or(NtfsError::TooShort)? as usize;
            if name_len % 2 != 0 || name_off < base + 36 {
                return Err(NtfsError::BadAttribute);
            }
            let raw = r
                .get(name_off..name_off + name_len)
                .ok_or(NtfsError::BadAttribute)?;
            let units: Vec<u16> = raw
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            out.push(UsnRecord {
                file,
                parent,
                usn,
                timestamp,
                reason,
                attributes,
                name: String::from_utf16_lossy(&units),
            });
        }
        off += len;
    }
    Ok((next, out))
}

/// O que aconteceu com um arquivo no intervalo lido, já consolidado.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub file: u128,
    /// Pai e nome mais recentes vistos.
    pub parent: u128,
    pub name: String,
    pub created: bool,
    pub deleted: bool,
    pub renamed: bool,
    pub data_changed: bool,
    /// Último USN do arquivo no intervalo.
    pub last_usn: i64,
}

/// Consolida os registros por arquivo, na ordem da primeira aparição.
/// Um arquivo criado e apagado no intervalo aparece com `created` e `deleted`.
pub fn summarize(records: &[UsnRecord]) -> Vec<Change> {
    let mut order: Vec<u128> = Vec::new();
    let mut by_file: HashMap<u128, Change> = HashMap::new();
    for r in records {
        let c = by_file.entry(r.file).or_insert_with(|| {
            order.push(r.file);
            Change {
                file: r.file,
                parent: r.parent,
                name: r.name.clone(),
                created: false,
                deleted: false,
                renamed: false,
                data_changed: false,
                last_usn: r.usn,
            }
        });
        // O nome antigo de uma renomeação não substitui o atual.
        if r.reason & reason::RENAME_OLD_NAME == 0 {
            c.parent = r.parent;
            c.name.clone_from(&r.name);
        }
        c.created |= r.reason & reason::FILE_CREATE != 0;
        c.deleted |= r.reason & reason::FILE_DELETE != 0;
        c.renamed |= r.reason & (reason::RENAME_OLD_NAME | reason::RENAME_NEW_NAME) != 0;
        c.data_changed |= r.reason & reason::DATA != 0;
        c.last_usn = c.last_usn.max(r.usn);
    }
    order
        .into_iter()
        .filter_map(|f| by_file.remove(&f))
        .collect()
}

#[cfg(test)]
pub(crate) mod testutil {
    /// Monta um registro V2 (`v3 = false`) ou V3.
    pub fn record(
        v3: bool,
        file: u128,
        parent: u128,
        usn: i64,
        reason: u32,
        name: &str,
    ) -> Vec<u8> {
        let units: Vec<u16> = name.encode_utf16().collect();
        let base = if v3 { 40 } else { 24 };
        let name_off = base + 36;
        let len = (name_off + units.len() * 2).div_ceil(8) * 8;
        let mut r = vec![0u8; len];
        r[0..4].copy_from_slice(&(len as u32).to_le_bytes());
        r[4..6].copy_from_slice(&(if v3 { 3u16 } else { 2 }).to_le_bytes());
        if v3 {
            r[8..24].copy_from_slice(&file.to_le_bytes());
            r[24..40].copy_from_slice(&parent.to_le_bytes());
        } else {
            r[8..16].copy_from_slice(&(file as u64).to_le_bytes());
            r[16..24].copy_from_slice(&(parent as u64).to_le_bytes());
        }
        r[base..base + 8].copy_from_slice(&usn.to_le_bytes());
        r[base + 16..base + 20].copy_from_slice(&reason.to_le_bytes());
        r[base + 32..base + 34].copy_from_slice(&((units.len() * 2) as u16).to_le_bytes());
        r[base + 34..base + 36].copy_from_slice(&(name_off as u16).to_le_bytes());
        for (i, u) in units.iter().enumerate() {
            r[name_off + 2 * i..name_off + 2 * i + 2].copy_from_slice(&u.to_le_bytes());
        }
        r
    }

    pub fn buffer(next: i64, records: &[Vec<u8>]) -> Vec<u8> {
        let mut b = next.to_le_bytes().to_vec();
        for r in records {
            b.extend_from_slice(r);
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::{buffer, record};
    use super::*;

    #[test]
    fn parses_v2_and_v3_and_summarizes() {
        let wide = (7u128 << 64) | 42;
        let b = buffer(
            9_000,
            &[
                record(false, 100, 5, 10, reason::FILE_CREATE, "novo.txt"),
                record(
                    false,
                    100,
                    5,
                    20,
                    reason::DATA_EXTEND | reason::CLOSE,
                    "novo.txt",
                ),
                record(false, 100, 5, 30, reason::RENAME_OLD_NAME, "novo.txt"),
                record(false, 100, 6, 40, reason::RENAME_NEW_NAME, "Relatório.txt"),
                record(
                    true,
                    wide,
                    5,
                    50,
                    reason::FILE_DELETE | reason::CLOSE,
                    "velho.bin",
                ),
            ],
        );
        let (next, recs) = parse_read_output(&b).unwrap();
        assert_eq!(next, 9_000);
        assert_eq!(recs.len(), 5);
        assert_eq!(recs[4].file, wide, "ID de 128 bits preservado");
        let ch = summarize(&recs);
        assert_eq!(ch.len(), 2);
        let a = &ch[0];
        assert!(a.created && a.renamed && a.data_changed && !a.deleted);
        assert_eq!(
            (a.parent, a.name.as_str(), a.last_usn),
            (6, "Relatório.txt", 40)
        );
        assert!(ch[1].deleted && !ch[1].created);
    }

    #[test]
    fn skips_v4_and_rejects_bad_records() {
        let mut v4 = vec![0u8; 16];
        v4[0..4].copy_from_slice(&16u32.to_le_bytes());
        v4[4..6].copy_from_slice(&4u16.to_le_bytes());
        let b = buffer(1, &[v4, record(false, 1, 5, 2, 0, "a")]);
        assert_eq!(parse_read_output(&b).unwrap().1.len(), 1);
        assert_eq!(parse_read_output(&[1, 2]), Err(NtfsError::TooShort));
        // Só o próximo USN, sem registros: válido.
        assert_eq!(parse_read_output(&7i64.to_le_bytes()).unwrap(), (7, vec![]));
        let mut bad = record(false, 1, 5, 2, 0, "a");
        bad[0..4].copy_from_slice(&12u32.to_le_bytes()); // não alinhado
        assert!(parse_read_output(&buffer(1, &[bad])).is_err());
        let mut bad = record(false, 1, 5, 2, 0, "abc");
        let l = bad.len();
        bad[24 + 32..24 + 34].copy_from_slice(&((l * 2) as u16).to_le_bytes()); // nome além do registro
        assert!(parse_read_output(&buffer(1, &[bad])).is_err());
        let mut bad = record(false, 1, 5, 2, 0, "a");
        bad[4] = 9; // versão desconhecida
        assert_eq!(
            parse_read_output(&buffer(1, &[bad])),
            Err(NtfsError::BadHeader)
        );
    }

    #[test]
    fn random_mutations_never_panic() {
        let base = buffer(
            5,
            &[
                record(false, 100, 5, 10, reason::FILE_CREATE, "arquivo.txt"),
                record(true, 1 << 70, 5, 11, reason::FILE_DELETE, "x"),
            ],
        );
        let mut seed: u64 = 0xD1B5_4A32_D192_ED03;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let mut b = base.clone();
            for _ in 0..(next() % 5 + 1) {
                let i = (next() % b.len() as u64) as usize;
                b[i] = next() as u8;
            }
            b.truncate((next() % (b.len() as u64 + 1)) as usize);
            if let Ok((_, r)) = parse_read_output(&b) {
                let _ = summarize(&r);
            }
        }
    }
}
