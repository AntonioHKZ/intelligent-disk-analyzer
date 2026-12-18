//! Backend portátil com `std::fs`. Não segue links nem cruza para outros volumes.

use std::io;
use std::path::Path;

use ida_index::{flags, Index};

use crate::{
    parallel_walk, root_display_name, DirItem, Listing, ScanControl, ScanCounters, ScanOptions,
};

pub fn scan(
    root: &Path,
    opts: &ScanOptions,
    ctl: &ScanControl,
) -> io::Result<(Index, ScanCounters)> {
    let meta = std::fs::symlink_metadata(root)?;
    if !meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "o caminho não é uma pasta",
        ));
    }
    let root_dev = device_of(&meta);
    Ok(parallel_walk(
        root,
        root_display_name(root),
        opts,
        ctl,
        |dir| list(dir, root_dev),
    ))
}

pub(crate) fn list(dir: &Path, root_dev: u64) -> io::Result<Listing> {
    let mut items = Vec::new();
    let mut reparse_skipped = 0;
    for ent in std::fs::read_dir(dir)? {
        let Ok(ent) = ent else { continue };
        // DirEntry::metadata não segue links simbólicos (Unix e Windows).
        let Ok(m) = ent.metadata() else { continue };
        let ft = m.file_type();
        let mut f = 0u16;
        let is_dir = ft.is_dir();
        let reparse = is_reparse(&m);
        if is_dir {
            f |= flags::DIR;
        }
        if reparse {
            f |= flags::REPARSE;
        }
        let other_volume = is_dir && device_of(&m) != root_dev;
        let descend = is_dir && !reparse && !other_volume;
        if reparse || other_volume {
            reparse_skipped += 1;
        }
        let (logical, allocated, file_id) = sizes(&m);
        let os_name = ent.file_name();
        let (name, exact) = match os_name.to_str() {
            Some(n) => (n.to_owned(), None),
            None => {
                f |= flags::NAME_LOSSY;
                (
                    os_name.to_string_lossy().into_owned(),
                    exact_units(&os_name),
                )
            }
        };
        items.push(DirItem {
            name,
            exact,
            flags: f,
            logical: if is_dir { 0 } else { logical },
            allocated: if is_dir { 0 } else { allocated },
            file_id: file_id.map(u128::from),
            modified: modified(&m),
            descend,
        });
    }
    Ok(Listing {
        items,
        reparse_skipped,
    })
}

#[cfg(unix)]
fn device_of(m: &std::fs::Metadata) -> u64 {
    use std::os::unix::fs::MetadataExt;
    m.dev()
}

#[cfg(not(unix))]
fn device_of(_: &std::fs::Metadata) -> u64 {
    0
}

#[cfg(unix)]
fn is_reparse(m: &std::fs::Metadata) -> bool {
    m.file_type().is_symlink()
}

#[cfg(windows)]
fn is_reparse(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & ida_ntfs::attr::REPARSE_POINT != 0
}

#[cfg(not(any(unix, windows)))]
fn is_reparse(m: &std::fs::Metadata) -> bool {
    m.file_type().is_symlink()
}

/// (lógico, alocado, id para hard links). O id só é informado quando há
/// mais de um nome, para não manter um conjunto com todos os arquivos.
#[cfg(unix)]
fn sizes(m: &std::fs::Metadata) -> (u64, u64, Option<u64>) {
    use std::os::unix::fs::MetadataExt;
    let id = (m.nlink() > 1 && !m.is_dir()).then(|| m.ino());
    (m.len(), m.blocks().saturating_mul(512), id)
}

#[cfg(not(unix))]
fn sizes(m: &std::fs::Metadata) -> (u64, u64, Option<u64>) {
    // Sem API portátil para o espaço alocado: usa o lógico.
    (m.len(), m.len(), None)
}

/// Nome original em UTF-16 (só no Windows; no Unix os nomes são bytes).
#[cfg(windows)]
fn exact_units(n: &std::ffi::OsStr) -> Option<Vec<u16>> {
    use std::os::windows::ffi::OsStrExt;
    Some(n.encode_wide().collect())
}

#[cfg(not(windows))]
fn exact_units(_: &std::ffi::OsStr) -> Option<Vec<u16>> {
    None
}

fn modified(m: &std::fs::Metadata) -> u64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| crate::unix_to_filetime(d.as_secs() as i64))
}
