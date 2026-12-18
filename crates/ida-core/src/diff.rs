//! "O que mudou desde a última análise" (Fase 4, ADR 0014): compara dois
//! índices da mesma unidade pelo caminho, com nomes sem diferença de
//! maiúsculas (como no NTFS). Só desce nas pastas cujo total mudou, então o
//! custo é o das partes que mudaram, não o do disco inteiro.
//!
//! O tamanho de cada pasta aqui conta **todos** os nomes de um arquivo com
//! hard links (o índice conta cada arquivo uma vez, no primeiro nome que
//! encontra, e essa escolha muda de uma análise para outra: WinSxS e System32
//! pareceriam trocar espaço entre si sem nada ter mudado).

use std::collections::HashMap;

use ida_index::{Index, NodeId};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Grew,
    Shrank,
    New,
    Gone,
}

/// Uma mudança: a pasta (ou arquivo) mais específica que explica a diferença.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    pub kind: Kind,
    /// Caminho a partir da raiz (do índice novo; do antigo para os removidos).
    pub path: String,
    /// Nó no índice novo (`None` para os removidos).
    pub node: Option<NodeId>,
    pub dir: bool,
    /// Espaço alocado antes e depois.
    pub before: u64,
    pub after: u64,
}

impl Change {
    pub fn delta(&self) -> i64 {
        self.after as i64 - self.before as i64
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Diff {
    pub before_total: u64,
    pub after_total: u64,
    /// Da maior mudança (em módulo) para a menor.
    pub changes: Vec<Change>,
    /// Pastas comparadas (as que tinham total diferente).
    pub visited: usize,
}

fn key(name: &str) -> String {
    name.to_lowercase()
}

/// Espaço de cada pasta contando todos os nomes de cada arquivo.
fn presence(idx: &Index) -> Vec<u64> {
    let mut p = vec![0u64; idx.len()];
    for n in 0..idx.len() as NodeId {
        let own = idx.own_size(n).1;
        if own == 0 {
            continue;
        }
        let mut cur = Some(n);
        let mut steps = 0;
        while let Some(c) = cur {
            p[c as usize] += own;
            cur = idx.parent(c);
            steps += 1;
            if steps > 4096 {
                break; // defesa contra ciclo
            }
        }
    }
    p
}

struct Side<'a> {
    idx: &'a Index,
    size: Vec<u64>,
}

/// Compara `old` com `new`. Mudanças menores que `min` bytes não aparecem
/// sozinhas (somadas, podem aparecer na pasta que as contém). Devolve no
/// máximo `limit` mudanças.
pub fn diff(old: &Index, new: &Index, min: u64, limit: usize) -> Diff {
    let mut d = Diff {
        before_total: if old.is_empty() {
            0
        } else {
            old.totals(Index::ROOT).allocated
        },
        after_total: if new.is_empty() {
            0
        } else {
            new.totals(Index::ROOT).allocated
        },
        ..Default::default()
    };
    if old.is_empty() || new.is_empty() {
        return d;
    }
    let min = min.max(1);
    let (o, n) = (
        Side {
            idx: old,
            size: presence(old),
        },
        Side {
            idx: new,
            size: presence(new),
        },
    );
    walk(&o, &n, Index::ROOT, Index::ROOT, min, &mut d, 0);
    d.changes.sort_by(|a, b| {
        b.delta()
            .unsigned_abs()
            .cmp(&a.delta().unsigned_abs())
            .then(a.path.cmp(&b.path))
    });
    d.changes.truncate(limit);
    d
}

/// Compara as pastas `o` e `n` e devolve quanto da diferença delas já foi
/// explicado por mudanças registradas lá dentro.
fn walk(os: &Side, ns: &Side, o: NodeId, n: NodeId, min: u64, d: &mut Diff, depth: usize) -> i128 {
    let (old, new) = (os.idx, ns.idx);
    let (so, sn) = (os.size[o as usize], ns.size[n as usize]);
    if so == sn && old.totals(o).files == new.totals(n).files {
        return 0;
    }
    d.visited += 1;
    let delta = sn as i128 - so as i128;
    if depth > 256 {
        return 0; // defesa contra índice malformado
    }
    let old_children: HashMap<String, NodeId> =
        old.children(o).map(|c| (key(old.name(c)), c)).collect();
    let mut seen: Vec<NodeId> = Vec::new();
    let mut explained: i128 = 0;
    fn record(d: &mut Diff, explained: &mut i128, c: Change) {
        *explained += c.delta() as i128;
        d.changes.push(c);
    }
    for c in new.children(n) {
        match old_children.get(&key(new.name(c))) {
            Some(&oc) => {
                seen.push(oc);
                let (a, b) = (os.size[oc as usize], ns.size[c as usize]);
                if new.is_dir(c) && old.is_dir(oc) {
                    explained += walk(os, ns, oc, c, min, d, depth + 1);
                } else if a.abs_diff(b) >= min {
                    record(
                        d,
                        &mut explained,
                        Change {
                            kind: if b > a { Kind::Grew } else { Kind::Shrank },
                            path: new.path(c, '\\'),
                            node: Some(c),
                            dir: new.is_dir(c),
                            before: a,
                            after: b,
                        },
                    );
                }
            }
            None => {
                let b = ns.size[c as usize];
                if b >= min {
                    record(
                        d,
                        &mut explained,
                        Change {
                            kind: Kind::New,
                            path: new.path(c, '\\'),
                            node: Some(c),
                            dir: new.is_dir(c),
                            before: 0,
                            after: b,
                        },
                    );
                }
            }
        }
    }
    seen.sort_unstable();
    for &oc in old_children.values() {
        if seen.binary_search(&oc).is_ok() {
            continue;
        }
        let a = os.size[oc as usize];
        if a >= min {
            record(
                d,
                &mut explained,
                Change {
                    kind: Kind::Gone,
                    path: old.path(oc, '\\'),
                    node: None,
                    dir: old.is_dir(oc),
                    before: a,
                    after: 0,
                },
            );
        }
    }
    // A pasta aparece quando a parte da mudança que nada lá dentro explica
    // é grande (muitas mudanças pequenas, ou a mudança é dela mesma).
    let rest = delta - explained;
    if n != Index::ROOT
        && rest.unsigned_abs() >= min as u128
        && rest.unsigned_abs() * 2 >= delta.unsigned_abs()
    {
        d.changes.push(Change {
            kind: if delta > 0 { Kind::Grew } else { Kind::Shrank },
            path: new.path(n, '\\'),
            node: Some(n),
            dir: true,
            before: so,
            after: sn,
        });
        return delta;
    }
    explained
}
