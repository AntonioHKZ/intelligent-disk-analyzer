//! Lado do auxiliar: conecta ao pipe do núcleo e atende os pedidos.

use std::path::Path;
use std::time::Instant;

use ida_scan::{scan, Backend, ScanControl, ScanError, ScanOptions};

use crate::guarded::Pipe;
use crate::protocol::{read_frame, write_frame, Counters, ErrorCode, ToBroker, ToCore};

/// Sem pedido por este tempo, o auxiliar encerra.
const IDLE_MS: u32 = 60_000;

struct Args {
    pipe: String,
    secret: [u8; 16],
    parent: u32,
}

fn parse(mut it: impl Iterator<Item = String>) -> Option<Args> {
    let (mut pipe, mut secret, mut parent) = (None, None, None);
    while let Some(k) = it.next() {
        let v = it.next()?;
        match k.as_str() {
            "--pipe" => pipe = Some(v),
            "--segredo" => secret = crate::session::unhex16(&v),
            "--pid" => parent = v.parse().ok(),
            _ => return None,
        }
    }
    Some(Args {
        pipe: pipe?,
        secret: secret?,
        parent: parent?,
    })
}

/// Executa o auxiliar. Código de saída: 0 normal, 2 argumentos, 3 canal recusado, 4 E/S.
pub fn run(args: impl Iterator<Item = String>) -> i32 {
    let Some(a) = parse(args) else {
        return 2;
    };
    let Ok(mut pipe) = Pipe::open(&a.pipe) else {
        return 3;
    };
    // O servidor do pipe precisa ser o núcleo que nos iniciou.
    if pipe.server_pid().ok() != Some(a.parent) {
        return 3;
    }
    pipe.timeout_ms = IDLE_MS;
    if write_frame(&mut pipe, &ToCore::Hello { secret: a.secret }.encode()).is_err() {
        return 4;
    }
    loop {
        let Ok(body) = read_frame(&mut pipe) else {
            return 0; // pipe fechado ou ocioso
        };
        let reply = match ToBroker::decode(&body) {
            Ok(ToBroker::Bye) => return 0,
            Ok(ToBroker::ReadMft { volume }) => read_mft(volume),
            Ok(ToBroker::ReadUsn {
                volume,
                journal_id,
                next_usn,
            }) => read_usn(volume, journal_id, next_usn),
            Ok(ToBroker::CleanComponents) => clean_components(),
            Err(e) => {
                let r = ToCore::Error {
                    code: ErrorCode::BadRequest,
                    message: e.to_string(),
                };
                let _ = write_frame(&mut pipe, &r.encode());
                return 3;
            }
        };
        if write_frame(&mut pipe, &reply.encode()).is_err() {
            return 4;
        }
    }
}

fn read_mft(volume: char) -> ToCore {
    let root = format!("{volume}:\\");
    let t = Instant::now();
    match scan(
        Path::new(&root),
        Backend::Mft,
        &ScanOptions::default(),
        &ScanControl::default(),
    ) {
        Ok(o) => ToCore::Mft {
            filesystem: o.filesystem.clone(),
            elapsed_ms: t.elapsed().as_millis() as u64,
            counters: Counters {
                access_denied: o.counters.access_denied,
                reparse_skipped: o.counters.reparse_skipped,
                other_errors: o.counters.other_errors,
                corrupt_records: o.counters.corrupt_records,
            },
            index: o.index.encode(),
        },
        Err(e) => {
            let code = match e {
                ScanError::NeedsElevation => ErrorCode::NeedsElevation,
                ScanError::Unsupported(_) => ErrorCode::Unsupported,
                ScanError::Io(_) => ErrorCode::Io,
                ScanError::Ntfs(_) => ErrorCode::Internal,
            };
            ToCore::Error {
                code,
                message: e.to_string(),
            }
        }
    }
}

fn read_usn(volume: char, journal_id: u64, next_usn: i64) -> ToCore {
    use ida_scan::usn::{read_changes, JournalPosition, UsnError};
    let since = JournalPosition {
        journal_id,
        first_usn: 0,
        next_usn,
    };
    match read_changes(volume, since) {
        Ok((now, changes)) => ToCore::Usn {
            journal_id: now.journal_id,
            first_usn: now.first_usn,
            next_usn: now.next_usn,
            changes,
        },
        Err(e) => {
            let code = match e {
                UsnError::NeedsElevation => ErrorCode::NeedsElevation,
                UsnError::NoJournal => ErrorCode::Unsupported,
                UsnError::JournalChanged | UsnError::Truncated | UsnError::TooMany => {
                    ErrorCode::Stale
                }
                UsnError::Io(_) => ErrorCode::Io,
                UsnError::Parse(_) => ErrorCode::Internal,
            };
            ToCore::Error {
                code,
                message: e.to_string(),
            }
        }
    }
}

/// `Dism.exe /Online /Cleanup-Image /StartComponentCleanup /NoRestart`, sem
/// `/ResetBase` (ADR 0015). O executável vem da pasta de sistema, nunca do
/// PATH, e os argumentos são fixos: o pedido não carrega nada.
#[cfg(windows)]
fn clean_components() -> ToCore {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 512];
    // SAFETY: buffer do tamanho informado.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    if n == 0 || n >= buf.len() {
        return ToCore::Error {
            code: ErrorCode::Internal,
            message: "pasta de sistema desconhecida".into(),
        };
    }
    let sys = String::from_utf16_lossy(&buf[..n]);
    // Antes do Windows 11 24H2, o DISM executa o `DismHost.exe` elevado a partir
    // da pasta temporária. A subpasta dele é fechada, mas a de cima seria a do
    // usuário, que poderia trocá-la: usa a `SystemTemp`, que só administradores
    // alteram, e não herda nenhuma variável de ambiente do usuário.
    let win = sys.rsplit_once('\\').map_or(sys.as_str(), |(w, _)| w);
    let temp = format!(r"{win}\SystemTemp");
    if let Err(e) = crate::trust::check_private_folder(Path::new(&temp)) {
        return ToCore::Error {
            code: ErrorCode::Unsupported,
            message: format!("o DISM exige uma pasta temporária protegida ({e}); use a Limpeza de Disco do Windows"),
        };
    }
    match std::process::Command::new(format!(r"{sys}\Dism.exe"))
        .args([
            "/Online",
            "/Cleanup-Image",
            "/StartComponentCleanup",
            "/NoRestart",
        ])
        .env_clear()
        .env("SystemRoot", win)
        .env("windir", win)
        .env("SystemDrive", &win[..2])
        .env("PATH", format!("{sys};{win}"))
        .env("TEMP", &temp)
        .env("TMP", &temp)
        .output()
    {
        Ok(o) => match o.status.code() {
            Some(0) => ToCore::Cleaned { restart: false },
            Some(3010) => ToCore::Cleaned { restart: true },
            Some(740) => ToCore::Error {
                code: ErrorCode::NeedsElevation,
                message: "o DISM exige administrador".into(),
            },
            c => ToCore::Error {
                code: ErrorCode::Io,
                message: format!(
                    "Dism.exe terminou com o código {}",
                    c.map_or("?".into(), |c| c.to_string())
                ),
            },
        },
        Err(e) => ToCore::Error {
            code: ErrorCode::Io,
            message: format!("Dism.exe: {e}"),
        },
    }
}

#[cfg(not(windows))]
fn clean_components() -> ToCore {
    ToCore::Error {
        code: ErrorCode::Unsupported,
        message: "só no Windows".into(),
    }
}
