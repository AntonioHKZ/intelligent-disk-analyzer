//! Consultas da interface ao índice: páginas de filhos, trilha e treemap.
//! O número do nó vem da interface e é validado; nada aqui entra em pânico.

use ida_index::{flags, Index, NodeId};

use crate::treemap::{squarify, Rect, Tile};

/// Maior página que a interface pode pedir (lista virtualizada).
pub const MAX_PAGE: usize = 1_000;
/// Maior quantidade de retângulos do treemap; o resto vira "outros".
pub const MAX_TILES: usize = 400;
/// Identificador do retângulo que agrupa os itens pequenos demais.
pub const OTHERS: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Order {
    /// Maior espaço alocado primeiro (padrão).
    Allocated,
    Logical,
    Files,
    /// Nome em ordem alfabética, sem diferenciar maiúsculas.
    Name,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub id: NodeId,
    pub name: String,
    pub dir: bool,
    pub allocated: u64,
    pub logical: u64,
    pub files: u32,
    pub flags: u16,
    pub has_children: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Page {
    /// Total de filhos do nó (para o tamanho da lista virtualizada).
    pub total: usize,
    /// Espaço alocado do próprio nó (base das porcentagens).
    pub allocated: u64,
    pub items: Vec<Item>,
}

/// Ordem dos filhos guardada entre pedidos de página: rolar uma pasta com
/// 100 mil itens não reordena tudo a cada página. Vale para um índice só;
/// quem troca de índice chama `clear`.
#[derive(Default)]
pub struct Cache {
    key: Option<(NodeId, Order)>,
    ids: Vec<NodeId>,
}

impl Cache {
    pub fn clear(&mut self) {
        self.key = None;
        self.ids = Vec::new();
    }

    fn sorted(&mut self, idx: &Index, node: NodeId, order: Order) -> &[NodeId] {
        if self.key != Some((node, order)) {
            self.ids = sorted_children(idx, node, order);
            self.key = Some((node, order));
        }
        &self.ids
    }
}

pub(crate) fn sorted_children(idx: &Index, node: NodeId, order: Order) -> Vec<NodeId> {
    let mut ids: Vec<NodeId> = idx.children(node).collect();
    // Empate desfeito pelo nome: a posição de um item é estável entre pedidos.
    match order {
        Order::Allocated => ids.sort_by_cached_key(|&c| {
            (
                std::cmp::Reverse(idx.totals(c).allocated),
                idx.name(c).to_lowercase(),
            )
        }),
        Order::Logical => ids.sort_by_cached_key(|&c| {
            (
                std::cmp::Reverse(idx.totals(c).logical),
                idx.name(c).to_lowercase(),
            )
        }),
        Order::Files => ids.sort_by_cached_key(|&c| {
            (
                std::cmp::Reverse(idx.totals(c).files),
                idx.name(c).to_lowercase(),
            )
        }),
        Order::Name => ids.sort_by_cached_key(|&c| idx.name(c).to_lowercase()),
    }
    ids
}

fn valid(idx: &Index, node: NodeId) -> bool {
    (node as usize) < idx.len()
}

pub fn item(idx: &Index, id: NodeId) -> Item {
    let t = idx.totals(id);
    Item {
        id,
        name: idx.name(id).to_owned(),
        dir: idx.is_dir(id),
        allocated: t.allocated,
        logical: t.logical,
        files: t.files,
        flags: idx.flags(id),
        has_children: idx.children(id).next().is_some(),
    }
}

/// Filhos de `node` ordenados, de `start` a `start + count` (no máximo `MAX_PAGE`).
pub fn children(
    idx: &Index,
    node: NodeId,
    order: Order,
    start: usize,
    count: usize,
) -> Option<Page> {
    children_cached(idx, &mut Cache::default(), node, order, start, count)
}

/// Como `children`, reaproveitando a ordenação guardada em `cache`.
pub fn children_cached(
    idx: &Index,
    cache: &mut Cache,
    node: NodeId,
    order: Order,
    start: usize,
    count: usize,
) -> Option<Page> {
    if !valid(idx, node) {
        return None;
    }
    let ids = cache.sorted(idx, node, order);
    let items = ids
        .iter()
        .skip(start)
        .take(count.min(MAX_PAGE))
        .map(|&c| item(idx, c))
        .collect();
    Some(Page {
        total: ids.len(),
        allocated: idx.totals(node).allocated,
        items,
    })
}

/// Posição de `child` entre os filhos de `node` na ordem dada (para voltar
/// à pasta de cima com o item de onde se veio selecionado).
pub fn position(
    idx: &Index,
    cache: &mut Cache,
    node: NodeId,
    order: Order,
    child: NodeId,
) -> Option<usize> {
    if !valid(idx, node) || !valid(idx, child) || idx.parent(child) != Some(node) {
        return None;
    }
    cache
        .sorted(idx, node, order)
        .iter()
        .position(|&c| c == child)
}

/// Que tipo de item a busca aceita.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    All,
    Dirs,
    Files,
}

/// Critérios da busca. Texto vazio aceita qualquer nome (só os filtros valem).
#[derive(Clone, Copy, Debug)]
pub struct Filter<'a> {
    pub text: &'a str,
    pub kind: Kind,
    pub min_allocated: u64,
}

/// Maior quantidade de resultados devolvida de uma vez.
pub const MAX_RESULTS: usize = 500;
/// Texto de busca mais longo aceito (o maior nome no NTFS tem 255).
pub const MAX_QUERY: usize = 255;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub item: Item,
    /// Pasta que contém o item, e o caminho dela.
    pub parent: NodeId,
    pub folder: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Search {
    /// Quantos itens atendem aos critérios (pode passar de `items.len()`).
    pub matches: usize,
    /// Os maiores, do maior para o menor.
    pub items: Vec<Found>,
}

struct Needle {
    lower: String,
    ascii: bool,
}

impl Needle {
    fn new(text: &str) -> Self {
        let lower = text.trim().to_lowercase();
        Needle {
            ascii: lower.is_ascii(),
            lower,
        }
    }

    fn matches(&self, name: &str) -> bool {
        let n = self.lower.as_bytes();
        if n.is_empty() {
            return true;
        }
        if name.is_ascii() {
            // Um nome ASCII continua ASCII em minúsculas: não contém um texto
            // de busca com acento.
            let h = name.as_bytes();
            self.ascii
                && h.len() >= n.len()
                && h.windows(n.len()).any(|w| w.eq_ignore_ascii_case(n))
        } else {
            name.to_lowercase().contains(&self.lower)
        }
    }
}

/// Itens da subárvore de `scope` (sem ele) que atendem a `filter`, os
/// `limit` maiores primeiro. Hard links duplicados ficam de fora.
pub fn search(idx: &Index, scope: NodeId, filter: Filter<'_>, limit: usize) -> Option<Search> {
    search_where(idx, scope, filter, limit, |_| true)
}

/// Como [`search`], só com os itens que `accept` aceita (ex.: uma categoria).
pub fn search_where(
    idx: &Index,
    scope: NodeId,
    filter: Filter<'_>,
    limit: usize,
    accept: impl Fn(NodeId) -> bool,
) -> Option<Search> {
    use std::cmp::Reverse;
    use std::collections::BinaryHeap;
    if !valid(idx, scope) || filter.text.chars().count() > MAX_QUERY {
        return None;
    }
    let needle = Needle::new(filter.text);
    let limit = limit.min(MAX_RESULTS);
    let mut heap: BinaryHeap<Reverse<(u64, Reverse<NodeId>)>> = BinaryHeap::new();
    let mut matches = 0usize;
    let mut visit = |id: NodeId| {
        let f = idx.flags(id);
        if f & flags::HARDLINK_DUP != 0 {
            return;
        }
        let dir = f & flags::DIR != 0;
        let kind_ok = match filter.kind {
            Kind::All => true,
            Kind::Dirs => dir,
            Kind::Files => !dir,
        };
        if !kind_ok {
            return;
        }
        let size = idx.totals(id).allocated;
        if size < filter.min_allocated || !needle.matches(idx.name(id)) || !accept(id) {
            return;
        }
        matches += 1;
        if limit > 0 {
            heap.push(Reverse((size, Reverse(id))));
            if heap.len() > limit {
                heap.pop();
            }
        }
    };
    if scope == Index::ROOT {
        // A subárvore da raiz é o índice inteiro: percorre a arena em ordem.
        (1..idx.len() as NodeId).for_each(&mut visit);
    } else {
        let mut stack: Vec<NodeId> = idx.children(scope).collect();
        while let Some(id) = stack.pop() {
            visit(id);
            stack.extend(idx.children(id));
        }
    }
    let items = heap
        .into_sorted_vec()
        .into_iter()
        .map(|Reverse((_, Reverse(id)))| {
            let parent = idx.parent(id).unwrap_or(Index::ROOT);
            Found {
                item: item(idx, id),
                parent,
                folder: idx.path(parent, '\\'),
            }
        })
        .collect();
    Some(Search { matches, items })
}

/// Caminho da raiz até `node` (inclusive), como (id, nome).
pub fn trail(idx: &Index, node: NodeId) -> Option<Vec<(NodeId, String)>> {
    if !valid(idx, node) {
        return None;
    }
    let mut out = Vec::new();
    let mut cur = Some(node);
    while let Some(c) = cur {
        out.push((c, idx.name(c).to_owned()));
        cur = idx.parent(c);
        if out.len() > idx.len() {
            return None; // defesa contra ciclo (não deveria acontecer)
        }
    }
    out.reverse();
    Some(out)
}

/// Caminho de `node` relativo à raiz, com `\\` entre os nomes (vazio na
/// raiz). É assim que as anotações do usuário se referem a um item.
pub fn relative_path(idx: &Index, node: NodeId) -> Option<String> {
    let t = trail(idx, node)?;
    Some(
        t.iter()
            .skip(1)
            .map(|(_, n)| n.as_str())
            .collect::<Vec<_>>()
            .join("\\"),
    )
}

/// Nó do caminho relativo `rel` (o inverso de `relative_path`).
pub fn resolve(idx: &Index, rel: &str) -> Option<NodeId> {
    if rel.is_empty() {
        return None;
    }
    idx.lookup(rel.split('\\'))
}

/// Treemap dos filhos de `node` em `w` × `h`. Os maiores ganham retângulo
/// próprio; o resto, se houver, vira um único retângulo `OTHERS`.
/// Hard links duplicados já valem 0 nos totais e não aparecem.
pub fn treemap(idx: &Index, node: NodeId, w: f64, h: f64) -> Option<Vec<Tile>> {
    if !valid(idx, node) || !(w.is_finite() && h.is_finite()) {
        return None;
    }
    let mut kids: Vec<(NodeId, u64)> = idx
        .children(node)
        .filter(|&c| idx.flags(c) & flags::HARDLINK_DUP == 0)
        .map(|c| (c, idx.totals(c).allocated))
        .filter(|&(_, s)| s > 0)
        .collect();
    kids.sort_unstable_by_key(|&(_, s)| std::cmp::Reverse(s));
    if kids.len() > MAX_TILES {
        let rest: u64 = kids[MAX_TILES - 1..].iter().map(|&(_, s)| s).sum();
        kids.truncate(MAX_TILES - 1);
        kids.push((OTHERS, rest));
        kids.sort_unstable_by_key(|&(_, s)| std::cmp::Reverse(s));
    }
    Some(squarify(
        &kids,
        Rect {
            x: 0.0,
            y: 0.0,
            w: w.max(0.0),
            h: h.max(0.0),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ida_index::{EntryMeta, IndexBuilder};

    fn sample(n_files: u64) -> Index {
        let mut b = IndexBuilder::new(0, "C:");
        let mut push = |key, parent, name: &str, dir: bool, size: u64| {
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
        };
        push(1, 0, "Jogos", true, 0);
        push(2, 0, "Windows", true, 0);
        push(3, 1, "zeta.pak", false, 500);
        push(4, 1, "Alfa.pak", false, 900);
        for i in 0..n_files {
            push(100 + i, 2, &format!("f{i}.dll"), false, 1 + i);
        }
        b.finish()
    }

    #[test]
    fn pages_are_sorted_and_bounded() {
        let idx = sample(2_500);
        let jogos = idx.lookup(["Jogos"]).unwrap();
        let p = children(&idx, jogos, Order::Allocated, 0, 10).unwrap();
        assert_eq!(p.total, 2);
        assert_eq!(p.items[0].name, "Alfa.pak");
        let p = children(&idx, jogos, Order::Name, 0, 10).unwrap();
        assert_eq!(
            p.items.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["Alfa.pak", "zeta.pak"]
        );
        let win = idx.lookup(["Windows"]).unwrap();
        let p = children(&idx, win, Order::Allocated, 100, 5_000).unwrap();
        assert_eq!(p.total, 2_500);
        assert_eq!(p.items.len(), MAX_PAGE, "página limitada");
        assert_eq!(p.items[0].allocated, 2_500 - 100);
        assert!(children(&idx, win, Order::Allocated, 10_000, 10)
            .unwrap()
            .items
            .is_empty());
        let root = children(&idx, Index::ROOT, Order::Allocated, 0, 10).unwrap();
        assert!(root.items.iter().all(|i| i.dir && i.has_children));
    }

    #[test]
    fn invalid_nodes_are_refused() {
        let idx = sample(3);
        let bad = idx.len() as NodeId;
        assert!(children(&idx, bad, Order::Name, 0, 10).is_none());
        assert!(trail(&idx, u32::MAX).is_none());
        assert!(treemap(&idx, bad, 10.0, 10.0).is_none());
        assert!(treemap(&idx, 0, f64::NAN, 10.0).is_none());
    }

    #[test]
    fn trail_goes_from_root() {
        let idx = sample(3);
        let f = idx.lookup(["Jogos", "zeta.pak"]).unwrap();
        let t: Vec<String> = trail(&idx, f)
            .unwrap()
            .into_iter()
            .map(|(_, n)| n)
            .collect();
        assert_eq!(t, ["C:", "Jogos", "zeta.pak"]);
    }

    #[test]
    fn treemap_groups_the_tail() {
        let idx = sample(1_000);
        let win = idx.lookup(["Windows"]).unwrap();
        let t = treemap(&idx, win, 800.0, 600.0).unwrap();
        assert_eq!(t.len(), MAX_TILES);
        assert_eq!(t.iter().filter(|r| r.id == OTHERS).count(), 1);
        let area: f64 = t.iter().map(|r| r.w * r.h).sum();
        assert!((area - 480_000.0).abs() < 1e-3);
    }

    #[test]
    fn cache_keeps_order_and_finds_positions() {
        let idx = sample(50);
        let win = idx.lookup(["Windows"]).unwrap();
        let mut c = Cache::default();
        let a = children_cached(&idx, &mut c, win, Order::Allocated, 0, 1_000).unwrap();
        let b = children_cached(&idx, &mut c, win, Order::Allocated, 10, 5).unwrap();
        assert_eq!(&a.items[10..15], &b.items[..]);
        assert_eq!(a.allocated, (1..=50).sum::<u64>());
        let f = idx.lookup(["Windows", "f49.dll"]).unwrap();
        assert_eq!(position(&idx, &mut c, win, Order::Allocated, f), Some(0));
        assert_eq!(
            position(&idx, &mut c, win, Order::Name, f).map(|p| p > 0),
            Some(true)
        );
        let jogos = idx.lookup(["Jogos"]).unwrap();
        assert_eq!(
            position(&idx, &mut c, jogos, Order::Name, f),
            None,
            "não é filho"
        );
        assert_eq!(position(&idx, &mut c, win, Order::Name, u32::MAX), None);
    }

    #[test]
    fn search_filters_and_ranks() {
        let idx = sample(30);
        let all = |text| Filter {
            text,
            kind: Kind::All,
            min_allocated: 0,
        };
        let r = search(&idx, Index::ROOT, all(".PAK"), 10).unwrap();
        assert_eq!(r.matches, 2);
        assert_eq!(r.items[0].item.name, "Alfa.pak");
        assert_eq!(r.items[0].folder, r"C:\Jogos");
        assert_eq!(r.items[0].parent, idx.lookup(["Jogos"]).unwrap());
        let r = search(&idx, Index::ROOT, all("f2"), 3).unwrap();
        assert_eq!(r.matches, 11, "f2 e f20..f29");
        assert_eq!(r.items.len(), 3);
        assert_eq!(r.items[0].item.name, "f29.dll");
        let dirs = Filter {
            kind: Kind::Dirs,
            ..all("")
        };
        assert_eq!(search(&idx, Index::ROOT, dirs, 10).unwrap().matches, 2);
        let big = Filter {
            kind: Kind::Files,
            min_allocated: 600,
            ..all("")
        };
        let r = search(&idx, Index::ROOT, big, 10).unwrap();
        assert_eq!(r.matches, 1);
        let jogos = idx.lookup(["Jogos"]).unwrap();
        assert_eq!(search(&idx, jogos, all("dll"), 10).unwrap().matches, 0);
        assert_eq!(search(&idx, jogos, all(""), 10).unwrap().matches, 2);
        assert!(search(&idx, u32::MAX, all(""), 10).is_none());
        let longo = "a".repeat(MAX_QUERY + 1);
        assert!(search(&idx, Index::ROOT, all(&longo), 10).is_none());
    }

    #[test]
    fn search_ignores_case_beyond_ascii() {
        let mut b = IndexBuilder::new(0, "C:");
        b.push(
            "Configurações",
            EntryMeta {
                key: 1,
                parent_key: 0,
                flags: flags::DIR,
                ..Default::default()
            },
        );
        let idx = b.finish();
        let f = |text| Filter {
            text,
            kind: Kind::All,
            min_allocated: 0,
        };
        assert_eq!(search(&idx, 0, f("CONFIGURAÇÕES"), 5).unwrap().matches, 1);
        assert_eq!(search(&idx, 0, f("  ações "), 5).unwrap().matches, 1);
    }

    #[test]
    fn relative_paths_round_trip() {
        let idx = sample(3);
        let f = idx.lookup(["Jogos", "zeta.pak"]).unwrap();
        assert_eq!(relative_path(&idx, f).as_deref(), Some(r"Jogos\zeta.pak"));
        assert_eq!(resolve(&idx, r"jogos\ZETA.pak"), Some(f));
        assert_eq!(relative_path(&idx, Index::ROOT).as_deref(), Some(""));
        assert_eq!(resolve(&idx, ""), None);
        assert_eq!(resolve(&idx, r"Jogos\nada"), None);
        assert_eq!(relative_path(&idx, u32::MAX), None);
    }
}
