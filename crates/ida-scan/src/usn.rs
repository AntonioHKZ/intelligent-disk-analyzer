//! Leitura do USN Journal: o que mudou num volume NTFS desde uma posição.
//!
//! - `journal_position`: identificador e posição atual do diário. Funciona
//!   sem administrador (pela pasta raiz) e é guardada com o snapshot.
//! - `read_changes`: lê os registros desde uma posição salva e os consolida
//!   por arquivo. Exige administrador (no app, pelo `ida-broker`).
//!
//! Se o diário foi recriado (outro identificador) ou já descartou o trecho
//! pedido, a resposta é erro: a única saída correta é uma nova análise.

use std::fmt;
use std::io;
use std::path::Path;

use ida_ntfs::usn::{parse_read_output, summarize, Change};
use windows_sys::Win32::Foundation::{
    ERROR_JOURNAL_DELETE_IN_PROGRESS, ERROR_JOURNAL_ENTRY_DELETED, ERROR_JOURNAL_NOT_ACTIVE,
};
use windows_sys::Win32::System::Ioctl::{
    FSCTL_QUERY_USN_JOURNAL, FSCTL_READ_USN_JOURNAL, READ_USN_JOURNAL_DATA_V1, USN_JOURNAL_DATA_V0,
};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::space::sys::{ioctl, open_root};
use crate::ScanError;

/// Posição do diário de um volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct JournalPosition {
    /// Muda quando o diário é apagado e recriado.
    pub journal_id: u64,
    /// Registro mais antigo ainda disponível.
    pub first_usn: i64,
    /// Próximo registro a ser escrito: "agora".
    pub next_usn: i64,
}

#[derive(Debug)]
pub enum UsnError {
    NeedsElevation,
    /// O volume não tem diário ativo.
    NoJournal,
    /// O diário foi recriado desde a posição salva.
    JournalChanged,
    /// O diário já descartou registros desde a posição salva.
    Truncated,
    /// Alterações demais para consolidar com segurança: faça uma nova análise.
    TooMany,
    Parse(ida_ntfs::NtfsError),
    Io(io::Error),
}

impl fmt::Display for UsnError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            UsnError::NeedsElevation => f.write_str("ler o diário exige administrador"),
            UsnError::NoJournal => f.write_str("o volume não tem diário de alterações ativo"),
            UsnError::JournalChanged => {
                f.write_str("o diário foi recriado: é preciso analisar de novo")
            }
            UsnError::Truncated => f.write_str(
                "o diário já descartou parte das alterações: é preciso analisar de novo",
            ),
            UsnError::TooMany => f.write_str("alterações demais: é preciso analisar de novo"),
            UsnError::Parse(e) => write!(f, "registro do diário inválido: {e}"),
            UsnError::Io(e) => write!(f, "erro ao ler o diário: {e}"),
        }
    }
}

impl std::error::Error for UsnError {}

/// Limite de registros lidos numa consulta (cada um tem ~100 bytes).
const MAX_RECORDS: usize = 5_000_000;

/// Posição atual do diário do volume que contém `p` (sem administrador).
pub fn journal_position(p: &Path) -> Option<JournalPosition> {
    let h = open_root(p)?;
    let j: USN_JOURNAL_DATA_V0 = ioctl(&h, FSCTL_QUERY_USN_JOURNAL)?;
    Some(JournalPosition {
        journal_id: j.UsnJournalID,
        first_usn: j.FirstUsn,
        next_usn: j.NextUsn,
    })
}

/// Alterações no volume `letter` desde `since`, consolidadas por arquivo, e a
/// posição em que a leitura parou (para a próxima consulta).
pub fn read_changes(
    letter: char,
    since: JournalPosition,
) -> Result<(JournalPosition, Vec<Change>), UsnError> {
    let root = format!("{letter}:\\");
    let now = journal_position(Path::new(&root)).ok_or(UsnError::NoJournal)?;
    if now.journal_id != since.journal_id {
        return Err(UsnError::JournalChanged);
    }
    if since.next_usn < now.first_usn {
        return Err(UsnError::Truncated);
    }
    let h = crate::mft::open_volume(letter).map_err(|e| match e {
        ScanError::NeedsElevation => UsnError::NeedsElevation,
        ScanError::Io(e) => UsnError::Io(e),
        e => UsnError::Io(io::Error::other(e.to_string())),
    })?;
    let mut records = Vec::new();
    let mut start = since.next_usn;
    let mut buf = vec![0u64; 64 * 1024 / 8];
    while start < now.next_usn {
        let input = READ_USN_JOURNAL_DATA_V1 {
            StartUsn: start,
            ReasonMask: u32::MAX,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 0,
            UsnJournalID: since.journal_id,
            MinMajorVersion: 2,
            MaxMajorVersion: 3,
        };
        let mut ret = 0u32;
        // SAFETY: entrada e saída com tamanhos informados; o buffer é alinhado a 8.
        let ok = unsafe {
            DeviceIoControl(
                h.0,
                FSCTL_READ_USN_JOURNAL,
                &input as *const _ as *const _,
                std::mem::size_of::<READ_USN_JOURNAL_DATA_V1>() as u32,
                buf.as_mut_ptr() as *mut _,
                (buf.len() * 8) as u32,
                &mut ret,
                std::ptr::null_mut(),
            )
        };
        if ok == 0 {
            let e = io::Error::last_os_error();
            return Err(match e.raw_os_error().map(|c| c as u32) {
                Some(ERROR_JOURNAL_NOT_ACTIVE) => UsnError::NoJournal,
                Some(ERROR_JOURNAL_DELETE_IN_PROGRESS) => UsnError::JournalChanged,
                Some(ERROR_JOURNAL_ENTRY_DELETED) => UsnError::Truncated,
                _ => UsnError::Io(e),
            });
        }
        // SAFETY: o sistema escreveu `ret` bytes no buffer.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, ret as usize) };
        let (next, recs) = parse_read_output(bytes).map_err(UsnError::Parse)?;
        records.extend(recs.into_iter().filter(|r| r.usn < now.next_usn));
        if records.len() > MAX_RECORDS {
            return Err(UsnError::TooMany);
        }
        if next <= start {
            break; // nada novo
        }
        start = next;
    }
    Ok((now, summarize(&records)))
}
