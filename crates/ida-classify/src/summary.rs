//! Visões de conjunto da classificação: a categoria de cada item (para filtrar
//! a busca) e quanto espaço cada categoria ocupa, com os maiores blocos (Painel,
//! telas Jogos e Aplicativos).

use std::collections::HashMap;

use ida_index::{flags, Index, NodeId};

use crate::{Anchor, Category, Classification, Safety};

/// Todas as categorias, na ordem estável da interface.
pub const CATEGORIES: [Category; 8] = [
    Category::System,
    Category::Program,
    Category::Game,
    Category::SharedComponent,
    Category::UserData,
    Category::Cache,
    Category::Development,
    Category::Unknown,
];

impl Category {
    /// Posição em [`CATEGORIES`].
    pub fn index(self) -> usize {
        CATEGORIES.iter().position(|&c| c == self).unwrap_or(7)
    }
}

/// Um trecho do disco com uma categoria e um dono: um jogo, um programa, um
/// cache. Os blocos de uma mesma categoria não se repetem uns dentro dos outros.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub node: NodeId,
    pub category: Category,
    pub safety: Safety,
    pub owner: Option<String>,
    /// A explicação vencedora ("Cache de shaders da NVIDIA...").
    pub what: String,
    /// Espaço alocado da subárvore (sem hard links repetidos).
    pub bytes: u64,
}

/// Espaço por categoria no índice inteiro.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Breakdown {
    /// Na ordem de [`CATEGORIES`]; soma o total da raiz.
    pub bytes: [u64; 8],
    /// Do maior para o menor.
    pub blocks: Vec<Block>,
}

impl Classification {
    /// O item mais restrito (Protegido ou Não recomendado modificar) **dentro**
    /// de `node`, sem contar o próprio: (item, segurança, explicação). Para não
    /// deixar uma pasta inteira ir para a Lixeira levando algo protegido.
    pub fn strictest_within(&self, idx: &Index, node: NodeId) -> Option<(NodeId, Safety, String)> {
        let inside = |mut n: NodeId| {
            let mut steps = 0;
            while let Some(p) = idx.parent(n) {
                if p == node {
                    return true;
                }
                n = p;
                steps += 1;
                if steps > idx.len() {
                    break;
                }
            }
            false
        };
        self.subtree
            .iter()
            .chain(self.node.iter())
            .filter(|(&n, a)| {
                (n as usize) < idx.len()
                    && n != node
                    && a.safety >= Safety::DoNotModify
                    && inside(n)
            })
            .map(|(&n, a)| (n, a.safety, a.evidence[0].what.clone()))
            .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
    }

    /// Categoria de cada item, com a mesma regra de [`Classification::verdict`]
    /// (alegação do próprio item, senão a da subárvore mais próxima), numa
    /// passada só.
    pub fn categories(&self, idx: &Index) -> Vec<Category> {
        let mut out = vec![Category::Unknown; idx.len()];
        if idx.is_empty() {
            return out;
        }
        let mut stack = vec![(Index::ROOT, Category::Unknown)];
        while let Some((n, inherited)) = stack.pop() {
            let below = self.subtree.get(&n).map_or(inherited, |a| a.category);
            out[n as usize] = if idx.flags(n) & flags::FS_METADATA != 0 {
                Category::System
            } else {
                self.node.get(&n).map_or(below, |a| a.category)
            };
            stack.extend(idx.children(n).map(|c| (c, below)));
        }
        out
    }

    /// Quanto cada categoria ocupa e os maiores blocos. Só olha as âncoras
    /// (milhares, não milhões de itens): cada âncora de subárvore cuja
    /// categoria muda em relação à de cima passa o seu total para a categoria
    /// nova.
    pub fn breakdown(&self, idx: &Index) -> Breakdown {
        let mut out = Breakdown::default();
        if idx.is_empty() {
            return out;
        }
        let mut bytes = [0i128; 8];
        bytes[Category::Unknown.index()] += idx.totals(Index::ROOT).allocated as i128;
        // Âncora de subárvore mais próxima acima de `n` (sem contar `n`).
        let above = |n: NodeId| -> Option<(NodeId, &Anchor)> {
            let mut cur = idx.parent(n);
            let mut steps = 0;
            while let Some(c) = cur {
                if let Some(a) = self.subtree.get(&c) {
                    return Some((c, a));
                }
                cur = idx.parent(c);
                steps += 1;
                if steps > idx.len() {
                    break;
                }
            }
            None
        };
        let mut shift = |from: Category, to: Category, size: u64| {
            if from != to {
                bytes[from.index()] -= size as i128;
                bytes[to.index()] += size as i128;
            }
        };
        for (&n, a) in &self.subtree {
            if (n as usize) >= idx.len() {
                continue;
            }
            let from = above(n).map_or(Category::Unknown, |(_, p)| p.category);
            shift(from, a.category, idx.totals(n).allocated);
        }
        // Alegação só do próprio item: conta para arquivos (o tamanho próprio
        // de uma pasta é só o índice dela).
        for (&n, a) in &self.node {
            if (n as usize) >= idx.len() || idx.is_dir(n) {
                continue;
            }
            let from = self
                .subtree
                .get(&n)
                .or_else(|| above(n).map(|(_, p)| p))
                .map_or(Category::Unknown, |p| p.category);
            shift(from, a.category, idx.totals(n).allocated);
        }
        for n in idx.children(Index::ROOT) {
            if idx.flags(n) & flags::FS_METADATA != 0 && !self.subtree.contains_key(&n) {
                let from = above(n).map_or(Category::Unknown, |(_, p)| p.category);
                shift(from, Category::System, idx.totals(n).allocated);
            }
        }
        for (o, b) in out.bytes.iter_mut().zip(bytes) {
            *o = b.max(0) as u64;
        }

        // Blocos: some a âncora dentro de outra da mesma categoria e do mesmo
        // dono (o mesmo produto); some também a que só agrupa outras da mesma
        // categoria com dono diferente (a biblioteca que contém os jogos).
        let mut container: HashMap<NodeId, bool> = HashMap::new();
        let mut nested = Vec::new();
        for (&n, a) in &self.subtree {
            if (n as usize) >= idx.len() {
                continue;
            }
            let mut cur = above(n);
            while let Some((p, pa)) = cur {
                if pa.category == a.category {
                    if pa.owner == a.owner {
                        nested.push(n);
                    } else {
                        container.insert(p, true);
                    }
                    break;
                }
                cur = above(p);
            }
        }
        nested.sort_unstable();
        out.blocks = self
            .subtree
            .iter()
            .filter(|(&n, _)| {
                (n as usize) < idx.len()
                    && nested.binary_search(&n).is_err()
                    && !container.contains_key(&n)
            })
            .map(|(&n, a)| Block {
                node: n,
                category: a.category,
                safety: a.safety,
                owner: a.owner.clone(),
                what: a.evidence[0].what.clone(),
                bytes: idx.totals(n).allocated,
            })
            .collect();
        out.blocks
            .sort_by(|a, b| b.bytes.cmp(&a.bytes).then(a.node.cmp(&b.node)));
        out
    }
}
