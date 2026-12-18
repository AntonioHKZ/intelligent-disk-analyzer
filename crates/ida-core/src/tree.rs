//! Árvore do Explorador: as linhas visíveis a partir de uma pasta, com as
//! subpastas que o usuário abriu. A interface pede só as linhas que mostra
//! (lista virtualizada); a ordem é calculada aqui, uma vez por mudança.

use std::collections::{HashMap, HashSet};

use ida_index::{Index, NodeId};

use crate::view::{sorted_children, Order};

/// Uma linha visível.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: NodeId,
    /// 0 para os filhos da pasta de cima da árvore.
    pub depth: u16,
    /// Posição entre os irmãos (a partir de 1) e quantos irmãos há
    /// (`aria-posinset` e `aria-setsize`).
    pub pos: u32,
    pub siblings: u32,
    /// Ancestral de nível 0 (o retângulo do treemap que contém a linha).
    pub top: NodeId,
}

/// Maior profundidade aberta (proteção; caminhos reais ficam bem abaixo).
const MAX_DEPTH: u16 = 1_000;

pub struct Tree {
    root: NodeId,
    order: Order,
    expanded: HashSet<NodeId>,
    /// Filhos ordenados das pastas que já apareceram (para a ordem atual).
    sorted: HashMap<NodeId, Vec<NodeId>>,
    rows: Vec<Row>,
}

impl Tree {
    /// Árvore com os filhos de `root`, todas as pastas fechadas.
    pub fn new(idx: &Index, root: NodeId, order: Order) -> Option<Tree> {
        if (root as usize) >= idx.len() {
            return None;
        }
        let mut t = Tree {
            root,
            order,
            expanded: HashSet::new(),
            sorted: HashMap::new(),
            rows: Vec::new(),
        };
        t.rebuild(idx);
        Some(t)
    }

    pub fn root(&self) -> NodeId {
        self.root
    }

    pub fn order(&self) -> Order {
        self.order
    }

    /// Muda a pasta de cima; as pastas abertas continuam abertas.
    pub fn set_root(&mut self, idx: &Index, root: NodeId) -> bool {
        if (root as usize) >= idx.len() {
            return false;
        }
        self.root = root;
        self.rebuild(idx);
        true
    }

    pub fn set_order(&mut self, idx: &Index, order: Order) {
        if order != self.order {
            self.order = order;
            self.sorted.clear();
            self.rebuild(idx);
        }
    }

    /// Abre ou fecha a pasta `id`, que precisa ser uma linha visível com
    /// filhos. Devolve se mudou algo.
    pub fn set_expanded(&mut self, idx: &Index, id: NodeId, open: bool) -> bool {
        if self.position(id).is_none() || idx.children(id).next().is_none() {
            return false;
        }
        let changed = if open {
            self.expanded.insert(id)
        } else {
            self.expanded.remove(&id)
        };
        if changed {
            self.rebuild(idx);
        }
        changed
    }

    pub fn is_expanded(&self, id: NodeId) -> bool {
        self.expanded.contains(&id)
    }

    pub fn len(&self) -> usize {
        self.rows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Linhas de `start` a `start + count` (o que existir).
    pub fn rows(&self, start: usize, count: usize) -> &[Row] {
        let a = start.min(self.rows.len());
        let b = a.saturating_add(count).min(self.rows.len());
        &self.rows[a..b]
    }

    /// Posição da linha de `id`, se estiver visível.
    pub fn position(&self, id: NodeId) -> Option<usize> {
        self.rows.iter().position(|r| r.id == id)
    }

    fn children(&mut self, idx: &Index, id: NodeId) -> &[NodeId] {
        let order = self.order;
        self.sorted
            .entry(id)
            .or_insert_with(|| sorted_children(idx, id, order))
    }

    fn rebuild(&mut self, idx: &Index) {
        // Pastas abertas que não são mais descendentes visíveis continuam
        // guardadas: voltam abertas quando reaparecerem.
        let mut rows = Vec::new();
        let first: Vec<NodeId> = self.children(idx, self.root).to_vec();
        // Pilha de (filhos, próximo índice, profundidade, topo).
        let mut stack: Vec<(Vec<NodeId>, usize, u16, NodeId)> = vec![(first, 0, 0, 0)];
        while let Some((kids, i, depth, top)) = stack.last_mut() {
            if *i >= kids.len() {
                stack.pop();
                continue;
            }
            let id = kids[*i];
            let (depth, n) = (*depth, kids.len() as u32);
            let top = if depth == 0 { id } else { *top };
            rows.push(Row {
                id,
                depth,
                pos: *i as u32 + 1,
                siblings: n,
                top,
            });
            *i += 1;
            if self.expanded.contains(&id) && depth < MAX_DEPTH {
                let sub = self.children(idx, id).to_vec();
                if !sub.is_empty() {
                    stack.push((sub, 0, depth + 1, top));
                }
            }
        }
        self.rows = rows;
        // A memória de ordenação só guarda pastas abertas e a de cima.
        let keep: HashSet<NodeId> = self.expanded.iter().copied().chain([self.root]).collect();
        self.sorted.retain(|k, _| keep.contains(k));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ida_index::{flags, EntryMeta, IndexBuilder};

    /// C: ── A (dir) ── a1 (10), a2 (30)
    ///    └─ B (dir) ── B1 (dir) ── b (5)
    ///    └─ c (100)
    fn sample() -> Index {
        let mut b = IndexBuilder::new(0, "C:");
        for (key, parent, name, dir, size) in [
            (1, 0, "A", true, 0),
            (2, 0, "B", true, 0),
            (3, 0, "c", false, 100),
            (4, 1, "a1", false, 10),
            (5, 1, "a2", false, 30),
            (6, 2, "B1", true, 0),
            (7, 6, "b", false, 5),
        ] {
            b.push(
                name,
                EntryMeta {
                    key,
                    parent_key: parent,
                    flags: if dir { flags::DIR } else { 0 },
                    logical: size,
                    allocated: size,
                    ..Default::default()
                },
            );
        }
        b.finish()
    }

    fn names(idx: &Index, t: &Tree) -> Vec<String> {
        t.rows(0, usize::MAX)
            .iter()
            .map(|r| format!("{}{}", "-".repeat(r.depth as usize), idx.name(r.id)))
            .collect()
    }

    #[test]
    fn expand_collapse_and_rows() {
        let idx = sample();
        let mut t = Tree::new(&idx, 0, Order::Allocated).unwrap();
        assert_eq!(names(&idx, &t), ["c", "A", "B"]);
        let a = idx.lookup(["A"]).unwrap();
        let b = idx.lookup(["B"]).unwrap();
        let b1 = idx.lookup(["B", "B1"]).unwrap();
        assert!(t.set_expanded(&idx, a, true));
        assert!(!t.set_expanded(&idx, a, true), "já aberta");
        assert_eq!(names(&idx, &t), ["c", "A", "-a2", "-a1", "B"]);
        assert!(!t.set_expanded(&idx, b1, true), "B1 ainda não está visível");
        assert!(t.set_expanded(&idx, b, true));
        assert!(t.set_expanded(&idx, b1, true));
        assert_eq!(names(&idx, &t), ["c", "A", "-a2", "-a1", "B", "-B1", "--b"]);
        let last = t.rows(6, 10)[0];
        assert_eq!(
            (last.depth, last.pos, last.siblings, last.top),
            (2, 1, 1, b)
        );
        let a2 = t.rows(2, 1)[0];
        assert_eq!((a2.pos, a2.siblings, a2.top), (1, 2, a));
        // Fechar B esconde B1, que volta aberta ao reabrir B.
        assert!(t.set_expanded(&idx, b, false));
        assert_eq!(t.len(), 5);
        assert!(t.set_expanded(&idx, b, true));
        assert_eq!(t.len(), 7);
        // Arquivo não abre.
        let c = idx.lookup(["c"]).unwrap();
        assert!(!t.set_expanded(&idx, c, true));
        assert_eq!(t.position(b1), Some(5));
        assert!(t.rows(100, 5).is_empty());
    }

    #[test]
    fn root_and_order_changes() {
        let idx = sample();
        let mut t = Tree::new(&idx, 0, Order::Allocated).unwrap();
        let a = idx.lookup(["A"]).unwrap();
        t.set_expanded(&idx, a, true);
        t.set_order(&idx, Order::Name);
        assert_eq!(names(&idx, &t), ["A", "-a1", "-a2", "B", "c"]);
        assert!(t.set_root(&idx, a));
        assert_eq!(names(&idx, &t), ["a1", "a2"]);
        assert_eq!(t.rows(0, 1)[0].top, idx.lookup(["A", "a1"]).unwrap());
        assert!(t.set_root(&idx, 0));
        assert_eq!(t.len(), 5, "A continua aberta");
        assert!(!t.set_root(&idx, u32::MAX));
        assert!(Tree::new(&idx, u32::MAX, Order::Name).is_none());
    }
}
