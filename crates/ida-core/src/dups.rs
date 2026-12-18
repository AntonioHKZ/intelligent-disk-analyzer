//! Duplicados (Fase 4, etapa 3; ADR 0014). Funil:
//! 1. mesmo tamanho, só pelo índice (nada é lido);
//! 2. SHA-256 dos primeiros e últimos 64 KB (e do tamanho);
//! 3. SHA-256 do arquivo inteiro, só para quem empatou no passo 2.
//!
//! A leitura fica atrás de [`Hasher`] (a de verdade é `crate::conteudo`, que
//! nunca baixa arquivos da nuvem), para o funil ser testado sem disco.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use ida_classify::Category;
use ida_index::{flags, Index, NodeId};

/// Menor arquivo considerado.
pub const MIN_SIZE: u64 = 1024 * 1024;
/// Quanto do começo e do fim entra no hash parcial.
pub const EDGE: u64 = 64 * 1024;
const PARTIAL_BYTES: u64 = 2 * EDGE;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub node: NodeId,
    /// Tamanho lógico (o que precisa ser igual).
    pub size: u64,
    /// Caminho completo, para abrir.
    pub path: String,
}

/// Arquivos que entram no funil: 1 MB ou mais, sem placeholders de nuvem,
/// pontos de reanálise, nomes extras de hard link, metadados ou pastas sem
/// acesso; e fora de Sistema, Programa, Componente e Jogo (cópias iguais
/// dentro de um jogo ou programa são normais e não são do usuário).
pub fn candidates(idx: &Index, cats: &[Category]) -> Vec<Candidate> {
    if cats.len() != idx.len() {
        return Vec::new();
    }
    let skip = flags::DIR
        | flags::HARDLINK_DUP
        | flags::CLOUD
        | flags::REPARSE
        | flags::FS_METADATA
        | flags::ACCESS_DENIED;
    let mut by_size: HashMap<u64, Vec<NodeId>> = HashMap::new();
    for n in 0..idx.len() as NodeId {
        if idx.flags(n) & skip != 0
            || matches!(
                cats[n as usize],
                Category::System | Category::Program | Category::SharedComponent | Category::Game
            )
        {
            continue;
        }
        let size = idx.own_size(n).0;
        if size >= MIN_SIZE {
            by_size.entry(size).or_default().push(n);
        }
    }
    let mut out: Vec<Candidate> = by_size
        .into_iter()
        .filter(|(_, v)| v.len() >= 2)
        .flat_map(|(size, v)| {
            v.into_iter().map(move |node| Candidate {
                node,
                size,
                path: String::new(),
            })
        })
        .collect();
    for c in &mut out {
        c.path = idx.path(c.node, '\\');
    }
    out.sort_by(|a, b| b.size.cmp(&a.size).then(a.node.cmp(&b.node)));
    out
}

/// Lê e resume o conteúdo de um arquivo.
pub trait Hasher {
    /// SHA-256 do tamanho, dos primeiros e dos últimos 64 KB.
    fn partial(&mut self, path: &str, size: u64) -> Result<[u8; 32], String>;
    /// SHA-256 do arquivo inteiro; deve parar (com erro) se `cancel` virar.
    fn full(&mut self, path: &str, size: u64, cancel: &AtomicBool) -> Result<[u8; 32], String>;
}

/// Andamento, lido pela interface enquanto o funil roda.
#[derive(Debug, Default)]
pub struct Progress {
    /// 1: começo e fim; 2: arquivo inteiro.
    pub stage: AtomicU64,
    pub files_total: AtomicU64,
    pub files_done: AtomicU64,
    pub bytes_total: AtomicU64,
    pub bytes_read: AtomicU64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub size: u64,
    pub nodes: Vec<NodeId>,
}

impl Group {
    /// Espaço que sobraria mantendo uma cópia.
    pub fn reclaimable(&self) -> u64 {
        self.size * (self.nodes.len() as u64 - 1)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outcome {
    /// Do que mais ocupa em cópias para o que menos ocupa.
    pub groups: Vec<Group>,
    /// Arquivos que não puderam ser lidos (em uso, sem permissão, na nuvem).
    pub unreadable: usize,
}

/// Parado pelo usuário.
#[derive(Debug, PartialEq, Eq)]
pub struct Cancelled;

/// Agrupa `items` pela chave; devolve só os grupos com 2 ou mais.
fn split<K: std::hash::Hash + Eq>(items: Vec<(K, Candidate)>) -> Vec<Vec<Candidate>> {
    let mut m: HashMap<K, Vec<Candidate>> = HashMap::new();
    for (k, c) in items {
        m.entry(k).or_default().push(c);
    }
    m.into_values().filter(|v| v.len() >= 2).collect()
}

/// Roda o funil sobre `cands` (saída de [`candidates`]).
pub fn find(
    cands: Vec<Candidate>,
    h: &mut dyn Hasher,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Result<Outcome, Cancelled> {
    let mut out = Outcome::default();
    let stop = || cancel.load(Ordering::Relaxed);
    // Passo 1: tamanho (as candidatas já vêm só com tamanhos repetidos).
    let by_size = split(cands.into_iter().map(|c| (c.size, c)).collect());
    // Passo 2: começo e fim.
    let n2: usize = by_size.iter().map(Vec::len).sum();
    progress.stage.store(1, Ordering::Relaxed);
    progress.files_total.store(n2 as u64, Ordering::Relaxed);
    progress.files_done.store(0, Ordering::Relaxed);
    let mut second = Vec::new();
    for group in by_size {
        let mut keyed = Vec::new();
        for c in group {
            if stop() {
                return Err(Cancelled);
            }
            progress.files_done.fetch_add(1, Ordering::Relaxed);
            progress
                .bytes_read
                .fetch_add(PARTIAL_BYTES.min(c.size), Ordering::Relaxed);
            match h.partial(&c.path, c.size) {
                Ok(k) => keyed.push((k, c)),
                Err(_) => out.unreadable += 1,
            }
        }
        second.extend(split(keyed));
    }
    // Passo 3: arquivo inteiro.
    progress.stage.store(2, Ordering::Relaxed);
    progress.files_total.store(
        second.iter().map(Vec::len).sum::<usize>() as u64,
        Ordering::Relaxed,
    );
    progress.files_done.store(0, Ordering::Relaxed);
    progress.bytes_total.store(
        second.iter().flat_map(|g| g.iter().map(|c| c.size)).sum(),
        Ordering::Relaxed,
    );
    for group in second {
        let mut keyed = Vec::new();
        for c in group {
            if stop() {
                return Err(Cancelled);
            }
            match h.full(&c.path, c.size, cancel) {
                Ok(k) => {
                    progress.bytes_read.fetch_add(c.size, Ordering::Relaxed);
                    keyed.push((k, c));
                }
                Err(_) if stop() => return Err(Cancelled),
                Err(_) => out.unreadable += 1,
            }
            progress.files_done.fetch_add(1, Ordering::Relaxed);
        }
        for g in split(keyed) {
            let mut nodes: Vec<NodeId> = g.iter().map(|c| c.node).collect();
            nodes.sort_unstable();
            out.groups.push(Group {
                size: g[0].size,
                nodes,
            });
        }
    }
    out.groups.sort_by(|a, b| {
        b.reclaimable()
            .cmp(&a.reclaimable())
            .then(a.nodes.cmp(&b.nodes))
    });
    Ok(out)
}

/// O funil lendo do disco de verdade, com a thread em E/S de segundo plano
/// (como a análise), para não disputar o disco com o que o usuário está usando.
pub fn find_on_disk(
    cands: Vec<Candidate>,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Result<Outcome, Cancelled> {
    let _bg = ida_scan::storage::BackgroundIo::enter(true);
    let mut h = crate::conteudo::Sha256Files::default();
    find(cands, &mut h, cancel, progress)
}
