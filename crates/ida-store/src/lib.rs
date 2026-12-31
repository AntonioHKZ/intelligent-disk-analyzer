//! Armazenamento do app (snapshots, histórico, configurações), restrito à
//! pasta de dados (ADR 0004 e 0010).
//!
//! `DataDir` é a única porta de escrita: valida cada caminho relativo antes de
//! tocar no disco e delega a gravação a `guarded`, onde ficam todas as chamadas
//! de escrita do crate.

use std::fmt;
use std::io;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

mod conta;
mod guarded;
pub mod history;
pub mod notes;
pub mod snapshot;

pub use conta::migrate;

/// Motivo de recusa de um caminho.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    Empty,
    /// Absoluto, com unidade ou prefixo `\\?\`.
    NotRelative,
    /// `..` ou `.`.
    Traversal,
    /// `:` (fluxo alternativo do NTFS) ou outro caractere inválido no Windows.
    InvalidChar,
    /// `CON`, `NUL`, `COM1`... (com ou sem extensão).
    ReservedName,
    /// Termina em ponto ou espaço: o Windows alteraria o nome.
    TrailingDotOrSpace,
    /// Um componente existente é junção ou link: a escrita poderia sair da pasta.
    ReparsePoint,
    /// A pasta desta conta foi criada por outra conta.
    Owner,
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Refusal::Empty => "caminho vazio",
            Refusal::NotRelative => "o caminho precisa ser relativo à pasta de dados",
            Refusal::Traversal => "o caminho não pode conter . ou ..",
            Refusal::InvalidChar => "caractere inválido no nome",
            Refusal::ReservedName => "nome reservado do Windows",
            Refusal::TrailingDotOrSpace => "nome terminado em ponto ou espaço",
            Refusal::ReparsePoint => "ponto de reanálise no caminho",
            Refusal::Owner => "a pasta pertence a outra conta do Windows",
        })
    }
}

#[derive(Debug)]
pub enum StoreError {
    Refused(Refusal),
    Io(io::Error),
    /// Conteúdo lido não é o esperado (arquivo corrompido ou de outra versão).
    Invalid(String),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Refused(r) => write!(f, "gravação recusada: {r}"),
            StoreError::Io(e) => write!(f, "erro de E/S: {e}"),
            StoreError::Invalid(m) => write!(f, "conteúdo inválido: {m}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<io::Error> for StoreError {
    fn from(e: io::Error) -> Self {
        StoreError::Io(e)
    }
}

const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$", "COM1", "COM2", "COM3", "COM4", "COM5",
    "COM6", "COM7", "COM8", "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8",
    "LPT9",
];

fn check_name(name: &str) -> Result<(), Refusal> {
    if name.is_empty() {
        return Err(Refusal::Empty);
    }
    if name
        .chars()
        .any(|c| matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*' | '\\' | '/') || c < ' ')
    {
        return Err(Refusal::InvalidChar);
    }
    if name.ends_with('.') || name.ends_with(' ') {
        return Err(Refusal::TrailingDotOrSpace);
    }
    let stem = name.split('.').next().unwrap_or(name).trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        return Err(Refusal::ReservedName);
    }
    Ok(())
}

/// Valida um caminho relativo à pasta de dados (sem tocar no disco).
pub fn validate(rel: &Path) -> Result<Vec<String>, Refusal> {
    let mut parts = Vec::new();
    for c in rel.components() {
        match c {
            Component::Normal(n) => {
                let n = n.to_str().ok_or(Refusal::InvalidChar)?;
                check_name(n)?;
                parts.push(n.to_owned());
            }
            Component::CurDir | Component::ParentDir => return Err(Refusal::Traversal),
            Component::RootDir | Component::Prefix(_) => return Err(Refusal::NotRelative),
        }
    }
    if parts.is_empty() {
        return Err(Refusal::Empty);
    }
    Ok(parts)
}

/// Pasta de dados do app: a única raiz onde o app grava.
pub struct DataDir {
    root: PathBuf,
}

impl DataDir {
    /// Abre (criando, se preciso) a pasta de dados. O caminho precisa ser
    /// absoluto e não pode ser ponto de reanálise.
    pub fn open(root: &Path) -> Result<Self, StoreError> {
        if !root.is_absolute() {
            return Err(StoreError::Refused(Refusal::NotRelative));
        }
        guarded::create_dir(root)?;
        let meta = std::fs::symlink_metadata(root)?;
        if is_reparse(&meta) {
            return Err(StoreError::Refused(Refusal::ReparsePoint));
        }
        Ok(DataDir {
            root: root.to_path_buf(),
        })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Caminho absoluto de `rel`, já validado; recusa pontos de reanálise
    /// existentes no caminho. Cria as subpastas se `create` for verdadeiro.
    fn resolve(&self, rel: &Path, create: bool) -> Result<PathBuf, StoreError> {
        let parts = validate(rel).map_err(StoreError::Refused)?;
        let mut p = self.root.clone();
        for (i, part) in parts.iter().enumerate() {
            p.push(part);
            match std::fs::symlink_metadata(&p) {
                Ok(m) if is_reparse(&m) => return Err(StoreError::Refused(Refusal::ReparsePoint)),
                Ok(_) => {}
                Err(e) if e.kind() == io::ErrorKind::NotFound => {
                    if create && i + 1 < parts.len() {
                        guarded::create_dir(&p)?;
                    }
                }
                Err(e) => return Err(e.into()),
            }
        }
        Ok(p)
    }

    /// Grava `bytes` em `rel` de forma atômica (ADR 0010).
    pub fn write(&self, rel: &Path, bytes: &[u8]) -> Result<(), StoreError> {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let dest = self.resolve(rel, true)?;
        let name = dest
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("arquivo");
        let tmp = dest.with_file_name(format!(
            ".{name}.{}-{}.tmp",
            std::process::id(),
            SEQ.fetch_add(1, Ordering::Relaxed)
        ));
        Ok(guarded::write_atomic(&tmp, &dest, bytes)?)
    }

    pub fn read(&self, rel: &Path) -> Result<Vec<u8>, StoreError> {
        let p = self.resolve(rel, false)?;
        Ok(std::fs::read(p)?)
    }

    /// Nomes dos arquivos de uma subpasta (vazia se ela não existir).
    pub fn list(&self, rel: &Path) -> Result<Vec<String>, StoreError> {
        let p = self.resolve(rel, false)?;
        let rd = match std::fs::read_dir(&p) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut out = Vec::new();
        for e in rd {
            let e = e?;
            if e.file_type()?.is_file() {
                if let Some(n) = e.file_name().to_str() {
                    out.push(n.to_owned());
                }
            }
        }
        out.sort();
        Ok(out)
    }

    /// Apaga `rel` (só dentro da pasta de dados).
    pub fn remove(&self, rel: &Path) -> Result<(), StoreError> {
        let p = self.resolve(rel, false)?;
        Ok(guarded::erase(&p)?)
    }
}

#[cfg(windows)]
fn is_reparse(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    m.file_attributes() & 0x400 != 0
}

#[cfg(not(windows))]
fn is_reparse(m: &std::fs::Metadata) -> bool {
    m.file_type().is_symlink()
}
