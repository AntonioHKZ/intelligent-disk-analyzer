//! Varredura de unidades e pastas, somente leitura.
//!
//! Três backends produzem o mesmo `Index`:
//! - `Portable`: `std::fs`, qualquer sistema. Referência para testes; no
//!   Windows não conhece o espaço alocado nem hard links.
//! - `WinApi`: enumeração com `GetFileInformationByHandleEx`, sem
//!   administrador, qualquer sistema de arquivos do Windows.
//! - `Mft`: leitura direta da MFT de um volume NTFS. Muito mais rápida,
//!   exige administrador.
//!
//! Nenhum backend abre arquivos ou pastas com permissão de escrita.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use ida_index::{flags, EntryMeta, Index, IndexBuilder};

pub mod freshness;
#[cfg(windows)]
mod mft;
mod portable;
pub mod space;
pub mod storage;
#[cfg(windows)]
pub mod usn;
#[cfg(windows)]
mod win_api;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Portable,
    WinApi,
    Mft,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Backend::Portable => "portable",
            Backend::WinApi => "win-api",
            Backend::Mft => "mft",
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct ScanOptions {
    /// Threads para os backends de enumeração. 0 = automático.
    pub threads: usize,
    /// Ler em prioridade de E/S de segundo plano (o computador continua
    /// responsivo; a varredura pode demorar mais se houver outra E/S).
    pub background_io: bool,
}

/// Estado compartilhado com a interface: progresso e cancelamento.
#[derive(Default)]
pub struct ScanControl {
    cancel: AtomicBool,
    pub entries: AtomicU64,
    pub bytes: AtomicU64,
}

impl ScanControl {
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
    pub fn is_cancelled(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct ScanCounters {
    pub access_denied: u64,
    pub reparse_skipped: u64,
    pub other_errors: u64,
    pub corrupt_records: u64,
}

pub struct ScanOutcome {
    pub index: Index,
    pub backend: Backend,
    pub elapsed: Duration,
    pub cancelled: bool,
    pub counters: ScanCounters,
    /// Sistema de arquivos do volume, quando conhecido (NTFS, ReFS, exFAT...).
    pub filesystem: Option<String>,
    /// SSD ou HD, pela penalidade de busca informada pelo driver.
    pub media: storage::MediaKind,
}

#[derive(Debug)]
pub enum ScanError {
    Io(io::Error),
    /// O backend exige privilégio de administrador.
    NeedsElevation,
    Unsupported(String),
    Ntfs(ida_ntfs::NtfsError),
}

impl std::fmt::Display for ScanError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ScanError::Io(e) => write!(f, "erro de E/S: {e}"),
            ScanError::NeedsElevation => f.write_str("este modo de leitura exige administrador"),
            ScanError::Unsupported(s) => write!(f, "não suportado: {s}"),
            ScanError::Ntfs(e) => write!(f, "estrutura NTFS inválida: {e}"),
        }
    }
}

impl std::error::Error for ScanError {}

impl From<io::Error> for ScanError {
    fn from(e: io::Error) -> Self {
        ScanError::Io(e)
    }
}

pub fn scan(
    root: &Path,
    backend: Backend,
    opts: &ScanOptions,
    ctl: &ScanControl,
) -> Result<ScanOutcome, ScanError> {
    let start = Instant::now();
    let (index, counters, filesystem) = match backend {
        Backend::Portable => {
            let (i, c) = portable::scan(root, opts, ctl)?;
            (i, c, None)
        }
        #[cfg(windows)]
        Backend::WinApi => win_api::scan(root, opts, ctl)?,
        #[cfg(windows)]
        Backend::Mft => {
            // A MFT é lida na thread de quem chama: segundo plano só durante a leitura.
            let _bg = storage::BackgroundIo::enter(opts.background_io);
            mft::scan(root, ctl)?
        }
        #[cfg(not(windows))]
        Backend::WinApi | Backend::Mft => {
            return Err(ScanError::Unsupported(format!(
                "backend {} só existe no Windows",
                backend.name()
            )))
        }
    };
    Ok(ScanOutcome {
        index,
        backend,
        elapsed: start.elapsed(),
        cancelled: ctl.is_cancelled(),
        counters,
        filesystem,
        media: storage::media_kind(root),
    })
}

/// Item de uma listagem de diretório.
pub(crate) struct DirItem {
    /// Nome para exibição (com U+FFFD se o original não for Unicode válido).
    pub name: String,
    /// Nome original em UTF-16 quando `name` não é exato (Windows).
    pub exact: Option<Vec<u16>>,
    pub flags: u16,
    pub logical: u64,
    pub allocated: u64,
    pub file_id: Option<u128>,
    pub modified: u64,
    /// Entrar nesta pasta (falso para pontos de reanálise e outros volumes).
    pub descend: bool,
}

pub(crate) struct Listing {
    pub items: Vec<DirItem>,
    pub reparse_skipped: u64,
}

struct Queue {
    tasks: Vec<(u64, PathBuf)>,
    pending: usize,
}

/// Percorre a árvore em paralelo. `list_dir` só lê; erros de permissão marcam
/// a pasta como inacessível em vez de interromper a varredura.
pub(crate) fn parallel_walk<F>(
    root: &Path,
    root_name: String,
    opts: &ScanOptions,
    ctl: &ScanControl,
    list_dir: F,
) -> (Index, ScanCounters)
where
    F: Fn(&Path) -> io::Result<Listing> + Sync,
{
    let threads = if opts.threads == 0 {
        std::thread::available_parallelism()
            .map_or(4, |n| n.get())
            .min(16)
    } else {
        opts.threads
    };
    let next_key = AtomicU64::new(1);
    let queue = Mutex::new(Queue {
        tasks: vec![(0, root.to_path_buf())],
        pending: 1,
    });
    let cv = Condvar::new();

    struct Local {
        b: IndexBuilder,
        counters: ScanCounters,
    }

    let results: Vec<Local> = std::thread::scope(|s| {
        let handles: Vec<_> = (0..threads)
            .map(|_| {
                s.spawn(|| {
                    let _bg = storage::BackgroundIo::enter(opts.background_io);
                    let mut local = Local {
                        b: IndexBuilder::new(0, ""),
                        counters: ScanCounters::default(),
                    };
                    let mut found = Vec::new();
                    loop {
                        let task = {
                            let mut q = queue.lock().unwrap();
                            loop {
                                if ctl.is_cancelled() {
                                    break None;
                                }
                                if let Some(t) = q.tasks.pop() {
                                    break Some(t);
                                }
                                if q.pending == 0 {
                                    break None;
                                }
                                q = cv.wait_timeout(q, Duration::from_millis(50)).unwrap().0;
                            }
                        };
                        let Some((key, path)) = task else { break };
                        match list_dir(&path) {
                            Ok(listing) => {
                                local.counters.reparse_skipped += listing.reparse_skipped;
                                let n = listing.items.len() as u64;
                                let mut bytes = 0u64;
                                for it in listing.items {
                                    let k = next_key.fetch_add(1, Ordering::Relaxed);
                                    if it.descend {
                                        found.push((k, child_path(&path, &it)));
                                    }
                                    bytes += it.allocated;
                                    let meta = EntryMeta {
                                        key: k,
                                        parent_key: key,
                                        flags: it.flags,
                                        logical: it.logical,
                                        allocated: it.allocated,
                                        file_id: it.file_id,
                                        modified: it.modified,
                                    };
                                    match &it.exact {
                                        Some(w) => local.b.push_exact(&it.name, w, meta),
                                        None => local.b.push(&it.name, meta),
                                    }
                                }
                                ctl.entries.fetch_add(n, Ordering::Relaxed);
                                ctl.bytes.fetch_add(bytes, Ordering::Relaxed);
                            }
                            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {
                                local.b.add_flags(key, flags::ACCESS_DENIED);
                                local.counters.access_denied += 1;
                            }
                            Err(_) => local.counters.other_errors += 1,
                        }
                        let mut q = queue.lock().unwrap();
                        q.pending += found.len();
                        q.tasks.append(&mut found);
                        q.pending -= 1;
                        drop(q);
                        cv.notify_all();
                    }
                    local
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|h| h.join().expect("thread de varredura falhou"))
            .collect()
    });

    let total: usize = results.iter().map(|l| l.b.len()).sum();
    let mut b = IndexBuilder::new(0, root_name).with_capacity(total);
    let mut counters = ScanCounters::default();
    for l in results {
        b.append(l.b);
        counters.access_denied += l.counters.access_denied;
        counters.reparse_skipped += l.counters.reparse_skipped;
        counters.other_errors += l.counters.other_errors;
    }
    (b.finish(), counters)
}

/// Caminho de um item da listagem, com o nome exato: uma pasta cujo nome não
/// é Unicode válido não pode ser aberta pelo nome de exibição.
fn child_path(parent: &Path, it: &DirItem) -> PathBuf {
    #[cfg(windows)]
    if let Some(w) = &it.exact {
        use std::os::windows::ffi::OsStringExt;
        return parent.join(std::ffi::OsString::from_wide(w));
    }
    parent.join(&it.name)
}

/// Converte segundos Unix em FILETIME (ticks de 100 ns desde 1601).
pub fn unix_to_filetime(secs: i64) -> u64 {
    ((secs + 11_644_473_600).max(0) as u64).saturating_mul(10_000_000)
}

pub(crate) fn root_display_name(root: &Path) -> String {
    let s = root.to_string_lossy();
    let t = s.trim_end_matches(['\\', '/']);
    if t.is_empty() {
        s.into_owned()
    } else {
        t.to_string()
    }
}
