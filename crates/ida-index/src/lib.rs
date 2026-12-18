//! Índice compacto em memória da árvore de arquivos de uma unidade.
//!
//! Cada entrada ocupa um `Node` de tamanho fixo numa arena (`Vec`), e os nomes
//! ficam num único `String` compartilhado. Os tamanhos agregados de cada
//! pasta são calculados de baixo para cima em `IndexBuilder::finish`.
//!
//! O construtor aceita entradas em qualquer ordem (a MFT não é hierárquica):
//! cada entrada traz uma chave própria e a chave do pai. Entradas cujo pai não
//! existe e ciclos de pais (MFT corrompida) vão para um nó "órfãos", nunca
//! somem nem travam o app.

use std::collections::{HashMap, HashSet};

mod snapshot;
pub use snapshot::SnapshotError;

pub type NodeId = u32;
const NONE: NodeId = u32::MAX;

/// Atributos de uma entrada.
pub mod flags {
    pub const DIR: u16 = 1 << 0;
    /// Ponto de reanálise (junção, link simbólico, pasta montada). Nunca é seguido.
    pub const REPARSE: u16 = 1 << 1;
    /// Outro nome (hard link) de um arquivo já contado: tamanho não entra nas somas.
    pub const HARDLINK_DUP: u16 = 1 << 2;
    pub const SPARSE: u16 = 1 << 3;
    pub const COMPRESSED: u16 = 1 << 4;
    /// Placeholder de nuvem (OneDrive e similares). Ler o conteúdo dispara download.
    pub const CLOUD: u16 = 1 << 5;
    /// Pasta que não pôde ser listada. O tamanho real é desconhecido, não zero.
    pub const ACCESS_DENIED: u16 = 1 << 6;
    pub const HIDDEN: u16 = 1 << 7;
    pub const SYSTEM: u16 = 1 << 8;
    /// Metadados do sistema de arquivos ($MFT, $LogFile...).
    pub const FS_METADATA: u16 = 1 << 9;
    /// Nó sintético que agrupa entradas sem pai válido.
    pub const ORPHAN: u16 = 1 << 10;
    /// Nome com UTF-16 inválido convertido com perdas.
    pub const NAME_LOSSY: u16 = 1 << 11;
    /// Possui fluxos de dados alternativos (ADS).
    pub const ADS: u16 = 1 << 12;
}

/// Metadados de uma entrada produzida por um backend de varredura.
/// O nome é passado separadamente para `IndexBuilder::push`, que o copia
/// para um buffer compartilhado (sem uma alocação por arquivo).
#[derive(Clone, Copy, Debug, Default)]
pub struct EntryMeta {
    /// Chave única da entrada no backend (ex.: número do registro na MFT).
    pub key: u64,
    pub parent_key: u64,
    pub flags: u16,
    /// Tamanho lógico (fim do arquivo), em bytes.
    pub logical: u64,
    /// Espaço realmente alocado no disco, em bytes.
    pub allocated: u64,
    /// Identidade do arquivo para detectar hard links. `None` quando o
    /// backend sabe que o arquivo tem um único nome. 128 bits: o ReFS usa IDs
    /// de 128 bits, e os 64 bits baixos não são únicos no volume.
    pub file_id: Option<u128>,
    /// Última modificação, em ticks de 100 ns desde 1601 (FILETIME).
    pub modified: u64,
}

/// Entrada pendente, achatada para 56 bytes (um `EntryMeta` com
/// `Option<u64>` ocuparia 64 antes do nome). O `file_id` presente é marcado
/// por `PENDING_HAS_FILE_ID` em `flags`, um bit que nenhuma flag pública usa.
#[derive(Clone, Copy)]
struct Pending {
    key: u64,
    parent_key: u64,
    logical: u64,
    allocated: u64,
    modified: u64,
    file_id: u64,
    name_off: u32,
    name_len: u16,
    flags: u16,
}

const PENDING_HAS_FILE_ID: u16 = 1 << 15;
/// O `file_id` não cabe em 64 bits: o campo guarda o índice em `IndexBuilder::wide_ids`.
const PENDING_WIDE_ID: u16 = 1 << 14;
const PENDING_MASK: u16 = PENDING_HAS_FILE_ID | PENDING_WIDE_ID;

#[derive(Clone, Copy, Debug)]
struct Node {
    parent: NodeId,
    first_child: NodeId,
    next_sibling: NodeId,
    name_off: u32,
    name_len: u16,
    flags: u16,
    /// Arquivos na subárvore (ocupa o alinhamento que sobraria no nó).
    files: u32,
    logical: u64,
    allocated: u64,
    modified: u64,
}

/// Somas de bytes de uma subárvore, guardadas à parte (16 bytes por nó).
#[derive(Clone, Copy, Debug, Default)]
struct Sums {
    logical: u64,
    allocated: u64,
}

/// Somas de uma subárvore.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Totals {
    pub logical: u64,
    pub allocated: u64,
    /// Arquivos (não pastas) na subárvore, sem contar hard links duplicados.
    pub files: u32,
}

/// Contadores do processo de construção, úteis para diagnóstico.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BuildStats {
    pub entries: u64,
    pub orphans: u64,
    pub cycle_nodes: u64,
    pub duplicate_keys: u64,
    pub hardlink_dups: u64,
}

struct Adjust {
    key: u64,
    logical: u64,
    allocated: u64,
    flags: u16,
}

pub struct IndexBuilder {
    root_key: u64,
    root_name: String,
    root_flags: u16,
    names: String,
    entries: Vec<Pending>,
    /// IDs de 128 bits que não cabem em 64 (ReFS). Vazio no NTFS.
    wide_ids: Vec<u128>,
    /// Nomes originais em UTF-16 de entradas cujo nome não é Unicode válido,
    /// por posição em `entries`. Quase sempre vazio.
    exact: Vec<(u32, Box<[u16]>)>,
    adjust: Vec<Adjust>,
}

impl IndexBuilder {
    pub fn new(root_key: u64, root_name: impl Into<String>) -> Self {
        Self {
            root_key,
            root_name: root_name.into(),
            root_flags: flags::DIR,
            names: String::new(),
            entries: Vec::new(),
            wide_ids: Vec::new(),
            exact: Vec::new(),
            adjust: Vec::new(),
        }
    }

    pub fn with_capacity(mut self, n: usize) -> Self {
        self.entries.reserve(n);
        self.names.reserve(n * 16);
        self
    }

    /// Como `push`, para um nome com UTF-16 inválido: `display` é a versão
    /// com substituições (U+FFFD) e `original` o nome exato, guardado à parte
    /// para que ações futuras atinjam o arquivo certo. Marca `NAME_LOSSY`.
    pub fn push_exact(&mut self, display: &str, original: &[u16], mut m: EntryMeta) {
        m.flags |= flags::NAME_LOSSY;
        self.exact
            .push((self.entries.len() as u32, original.into()));
        self.push(display, m);
    }

    pub fn push(&mut self, name: &str, m: EntryMeta) {
        // Nomes do NTFS têm no máximo 255 unidades UTF-16 (até 765 bytes em UTF-8).
        let n = truncate_utf8(name, u16::MAX as usize);
        let name_off = self.names.len() as u32;
        self.names.push_str(n);
        debug_assert!(m.flags & PENDING_MASK == 0);
        let (file_id, id_flags) = match m.file_id {
            None => (0, 0),
            Some(id) => match u64::try_from(id) {
                Ok(narrow) => (narrow, PENDING_HAS_FILE_ID),
                Err(_) => {
                    self.wide_ids.push(id);
                    (
                        (self.wide_ids.len() - 1) as u64,
                        PENDING_HAS_FILE_ID | PENDING_WIDE_ID,
                    )
                }
            },
        };
        self.entries.push(Pending {
            key: m.key,
            parent_key: m.parent_key,
            logical: m.logical,
            allocated: m.allocated,
            modified: m.modified,
            file_id,
            name_off,
            name_len: n.len() as u16,
            flags: (m.flags & !PENDING_MASK) | id_flags,
        });
    }

    /// Junta outro construtor (ex.: o de outra thread). A raiz de `other` é ignorada.
    pub fn append(&mut self, other: IndexBuilder) {
        let shift = self.names.len() as u32;
        let wide_shift = self.wide_ids.len() as u64;
        let entry_shift = self.entries.len() as u32;
        self.names.push_str(&other.names);
        self.wide_ids.extend(other.wide_ids);
        self.exact
            .extend(other.exact.into_iter().map(|(i, n)| (i + entry_shift, n)));
        self.entries.extend(other.entries.into_iter().map(|mut p| {
            p.name_off += shift;
            if p.flags & PENDING_WIDE_ID != 0 {
                p.file_id += wide_shift;
            }
            p
        }));
        self.adjust.extend(other.adjust);
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Soma tamanhos a uma entrada já enviada (ex.: dados em registro de extensão da MFT).
    pub fn adjust_size(&mut self, key: u64, logical: u64, allocated: u64) {
        self.adjust.push(Adjust {
            key,
            logical,
            allocated,
            flags: 0,
        });
    }

    /// Acrescenta atributos a uma entrada (ex.: pasta com acesso negado).
    pub fn add_flags(&mut self, key: u64, f: u16) {
        self.adjust.push(Adjust {
            key,
            logical: 0,
            allocated: 0,
            flags: f,
        });
    }

    pub fn finish(self) -> Index {
        let IndexBuilder {
            root_key,
            root_name,
            root_flags,
            mut names,
            entries,
            wide_ids,
            exact,
            adjust,
        } = self;
        let mut stats = BuildStats {
            entries: entries.len() as u64,
            ..Default::default()
        };
        let mut nodes: Vec<Node> = Vec::with_capacity(entries.len() + 2);
        let mut ids = KeyMap::new(&entries, root_key);

        let push_node = |names: &mut String, name: &str, flags: u16| -> Node {
            let off = names.len() as u32;
            let n = truncate_utf8(name, u16::MAX as usize);
            names.push_str(n);
            Node {
                parent: NONE,
                first_child: NONE,
                next_sibling: NONE,
                name_off: off,
                name_len: n.len() as u16,
                flags,
                files: 0,
                logical: 0,
                allocated: 0,
                modified: 0,
            }
        };

        nodes.push(push_node(&mut names, &root_name, root_flags | flags::DIR));
        ids.insert(root_key, 0);

        let mut seen_files: HashSet<u64> = HashSet::new();
        let mut seen_wide: HashSet<u128> = HashSet::new();
        // Nomes exatos: posição na lista de entradas -> nó (entradas descartadas somem).
        let mut exact_in = exact.into_iter().peekable();
        let mut exact_out: Vec<(NodeId, Box<[u16]>)> = Vec::new();
        for (pos, e) in entries.into_iter().enumerate() {
            let pos = pos as u32;
            let original = match exact_in.peek() {
                Some((p, _)) if *p == pos => exact_in.next().map(|(_, n)| n),
                _ => None,
            };
            if e.key == root_key {
                nodes[0].modified = e.modified;
                nodes[0].flags |= e.flags | flags::DIR;
                nodes[0].logical += e.logical;
                nodes[0].allocated += e.allocated;
                continue;
            }
            if ids.get(e.key).is_some() {
                stats.duplicate_keys += 1;
                continue;
            }
            let mut f = e.flags & !PENDING_MASK;
            let repeated = f & flags::DIR == 0
                && e.flags & PENDING_HAS_FILE_ID != 0
                && !if e.flags & PENDING_WIDE_ID != 0 {
                    seen_wide.insert(wide_ids[e.file_id as usize])
                } else {
                    seen_files.insert(e.file_id)
                };
            if repeated {
                f |= flags::HARDLINK_DUP;
                stats.hardlink_dups += 1;
            }
            let id = nodes.len() as NodeId;
            ids.insert(e.key, id);
            if let Some(n) = original {
                exact_out.push((id, n));
            }
            // Até a ligação, os campos de ligação guardam a chave do pai
            // (sem um vetor de chaves à parte: 8 bytes a menos por entrada no pico).
            nodes.push(Node {
                parent: NONE,
                first_child: e.parent_key as u32,
                next_sibling: (e.parent_key >> 32) as u32,
                name_off: e.name_off,
                name_len: e.name_len,
                flags: f,
                files: 0,
                logical: e.logical,
                allocated: e.allocated,
                modified: e.modified,
            });
        }
        drop(seen_files);
        drop(seen_wide);
        drop(wide_ids);

        for a in adjust {
            if a.key == root_key {
                nodes[0].flags |= a.flags;
                nodes[0].logical = nodes[0].logical.saturating_add(a.logical);
                nodes[0].allocated = nodes[0].allocated.saturating_add(a.allocated);
            } else if let Some(id) = ids.get(a.key) {
                let n = &mut nodes[id as usize];
                n.logical = n.logical.saturating_add(a.logical);
                n.allocated = n.allocated.saturating_add(a.allocated);
                n.flags |= a.flags;
            }
        }

        // Resolve a chave do pai de cada nó; depois limpa os campos de ligação.
        for n in nodes.iter_mut().skip(1) {
            let pk = u64::from(n.first_child) | (u64::from(n.next_sibling) << 32);
            n.parent = ids.get(pk).unwrap_or(NONE);
            n.first_child = NONE;
            n.next_sibling = NONE;
        }
        drop(ids);

        // Liga cada nó ao pai.
        let mut orphan_roots = Vec::new();
        for id in 1..nodes.len() {
            match nodes[id].parent {
                p if p != NONE && p as usize != id => link(&mut nodes, p, id as NodeId),
                _ => {
                    nodes[id].parent = NONE;
                    orphan_roots.push(id as NodeId);
                }
            }
        }

        let mut orphan_box = NONE;
        let mut ensure_box = |nodes: &mut Vec<Node>, names: &mut String| -> NodeId {
            if orphan_box == NONE {
                let n = push_node(names, "<sem pasta pai>", flags::DIR | flags::ORPHAN);
                nodes.push(n);
                orphan_box = (nodes.len() - 1) as NodeId;
                link(nodes, 0, orphan_box);
            }
            orphan_box
        };
        if !orphan_roots.is_empty() {
            let b = ensure_box(&mut nodes, &mut names);
            for &id in &orphan_roots {
                link(&mut nodes, b, id);
            }
            stats.orphans = orphan_roots.len() as u64;
        }

        // Ciclos de pais não são alcançáveis a partir da raiz: achata-os sob "órfãos".
        let visited = reachable(&nodes);
        let unreachable: Vec<NodeId> = (0..nodes.len() as NodeId)
            .filter(|&i| !visited[i as usize])
            .collect();
        if !unreachable.is_empty() {
            for &id in &unreachable {
                nodes[id as usize].first_child = NONE;
            }
            let b = ensure_box(&mut nodes, &mut names);
            for &id in &unreachable {
                link(&mut nodes, b, id);
            }
            stats.cycle_nodes = unreachable.len() as u64;
        }

        let mut tot = aggregate(&mut nodes);

        nodes.shrink_to_fit();
        names.shrink_to_fit();
        tot.shrink_to_fit();
        exact_out.shrink_to_fit();
        Index {
            nodes,
            names,
            tot,
            exact: exact_out,
            stats,
        }
    }
}

/// Chave do backend -> nó. Chaves pequenas e densas (sequenciais na
/// enumeração, números de registro na MFT) usam uma tabela direta de 4 bytes
/// por chave; o resto cai num `HashMap`.
struct KeyMap {
    dense: Vec<NodeId>,
    sparse: HashMap<u64, NodeId>,
}

impl KeyMap {
    fn new(entries: &[Pending], root_key: u64) -> Self {
        let limit = (entries.len() as u64).saturating_mul(2).max(1024);
        let max = entries
            .iter()
            .map(|p| p.key)
            .chain([root_key])
            .filter(|&k| k < limit)
            .max()
            .map_or(0, |k| k + 1);
        KeyMap {
            dense: vec![NONE; max as usize],
            sparse: HashMap::new(),
        }
    }
    fn get(&self, k: u64) -> Option<NodeId> {
        match self.dense.get(k as usize) {
            Some(&v) if (k as usize) < self.dense.len() => (v != NONE).then_some(v),
            _ => self.sparse.get(&k).copied(),
        }
    }
    fn insert(&mut self, k: u64, v: NodeId) {
        match self.dense.get_mut(k as usize) {
            Some(slot) => *slot = v,
            None => {
                self.sparse.insert(k, v);
            }
        }
    }
}

fn truncate_utf8(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

fn link(nodes: &mut [Node], parent: NodeId, child: NodeId) {
    let first = nodes[parent as usize].first_child;
    let c = &mut nodes[child as usize];
    c.parent = parent;
    c.next_sibling = first;
    nodes[parent as usize].first_child = child;
}

fn reachable(nodes: &[Node]) -> Vec<bool> {
    let mut seen = vec![false; nodes.len()];
    let mut stack = vec![0 as NodeId];
    while let Some(id) = stack.pop() {
        if std::mem::replace(&mut seen[id as usize], true) {
            continue;
        }
        let mut c = nodes[id as usize].first_child;
        while c != NONE {
            if !seen[c as usize] {
                stack.push(c);
            }
            c = nodes[c as usize].next_sibling;
        }
    }
    seen
}

/// Totais de cada subárvore e contagem de arquivos (no próprio nó), de baixo
/// para cima pela pré-ordem invertida. Exige uma árvore válida (sem ciclos).
fn aggregate(nodes: &mut [Node]) -> Vec<Sums> {
    let order = preorder(nodes);
    let mut tot: Vec<Sums> = nodes
        .iter_mut()
        .map(|n| {
            if n.flags & flags::HARDLINK_DUP != 0 {
                n.files = 0;
                Sums::default()
            } else {
                n.files = u32::from(n.flags & flags::DIR == 0);
                Sums {
                    logical: n.logical,
                    allocated: n.allocated,
                }
            }
        })
        .collect();
    for &id in order.iter().rev() {
        let p = nodes[id as usize].parent;
        if p != NONE {
            let c = tot[id as usize];
            let t = &mut tot[p as usize];
            t.logical = t.logical.saturating_add(c.logical);
            t.allocated = t.allocated.saturating_add(c.allocated);
            let f = nodes[id as usize].files;
            let pf = &mut nodes[p as usize].files;
            *pf = pf.saturating_add(f);
        }
    }
    tot
}

fn preorder(nodes: &[Node]) -> Vec<NodeId> {
    let mut out = Vec::with_capacity(nodes.len());
    let mut stack = vec![0 as NodeId];
    while let Some(id) = stack.pop() {
        out.push(id);
        let mut c = nodes[id as usize].first_child;
        while c != NONE {
            stack.push(c);
            c = nodes[c as usize].next_sibling;
        }
    }
    out
}

/// Árvore pronta para consulta. Imutável: uma reanálise gera um novo índice.
pub struct Index {
    nodes: Vec<Node>,
    names: String,
    tot: Vec<Sums>,
    /// Nomes exatos (UTF-16) dos nós com `NAME_LOSSY`, em ordem de nó.
    exact: Vec<(NodeId, Box<[u16]>)>,
    stats: BuildStats,
}

impl Index {
    pub const ROOT: NodeId = 0;

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.len() <= 1
    }

    pub fn stats(&self) -> BuildStats {
        self.stats
    }

    pub fn name(&self, id: NodeId) -> &str {
        let n = &self.nodes[id as usize];
        &self.names[n.name_off as usize..n.name_off as usize + n.name_len as usize]
    }

    /// Nome original em UTF-16 quando ele não é Unicode válido (`NAME_LOSSY`);
    /// `None` quando `name` já é exato.
    pub fn exact_name(&self, id: NodeId) -> Option<&[u16]> {
        self.exact
            .binary_search_by_key(&id, |(n, _)| *n)
            .ok()
            .map(|i| &*self.exact[i].1)
    }

    /// Caminho exato em UTF-16, para operar no arquivo certo mesmo com nomes
    /// que não são Unicode válido. `sep` é o separador (ex.: `'\\' as u16`).
    pub fn path_wide(&self, id: NodeId, sep: u16) -> Vec<u16> {
        let mut parts = Vec::new();
        let mut cur = Some(id);
        while let Some(c) = cur {
            parts.push(c);
            cur = self.parent(c);
        }
        let mut out: Vec<u16> = Vec::new();
        for (i, &c) in parts.iter().rev().enumerate() {
            if i > 0 && out.last() != Some(&sep) {
                out.push(sep);
            }
            match self.exact_name(c) {
                Some(w) => out.extend_from_slice(w),
                None => out.extend(self.name(c).encode_utf16()),
            }
        }
        out
    }

    pub fn flags(&self, id: NodeId) -> u16 {
        self.nodes[id as usize].flags
    }

    pub fn is_dir(&self, id: NodeId) -> bool {
        self.flags(id) & flags::DIR != 0
    }

    pub fn parent(&self, id: NodeId) -> Option<NodeId> {
        let p = self.nodes[id as usize].parent;
        (p != NONE).then_some(p)
    }

    /// Tamanho próprio da entrada (para pastas, o índice de diretório).
    pub fn own_size(&self, id: NodeId) -> (u64, u64) {
        let n = &self.nodes[id as usize];
        (n.logical, n.allocated)
    }

    pub fn modified(&self, id: NodeId) -> u64 {
        self.nodes[id as usize].modified
    }

    pub fn totals(&self, id: NodeId) -> Totals {
        let s = self.tot[id as usize];
        Totals {
            logical: s.logical,
            allocated: s.allocated,
            files: self.nodes[id as usize].files,
        }
    }

    pub fn children(&self, id: NodeId) -> Children<'_> {
        Children {
            idx: self,
            next: self.nodes[id as usize].first_child,
        }
    }

    pub fn find_child(&self, id: NodeId, name: &str) -> Option<NodeId> {
        self.children(id)
            .find(|&c| self.name(c).eq_ignore_ascii_case(name) || self.name(c) == name)
    }

    /// Resolve um caminho relativo à raiz, como `["Windows", "System32"]`.
    pub fn lookup<'a>(&self, parts: impl IntoIterator<Item = &'a str>) -> Option<NodeId> {
        parts
            .into_iter()
            .try_fold(Self::ROOT, |id, p| self.find_child(id, p))
    }

    pub fn path(&self, id: NodeId, sep: char) -> String {
        let mut parts = Vec::new();
        let mut cur = Some(id);
        while let Some(c) = cur {
            parts.push(self.name(c));
            cur = self.parent(c);
        }
        let mut s = String::new();
        for (i, p) in parts.iter().rev().enumerate() {
            if i > 0 && !s.ends_with(sep) {
                s.push(sep);
            }
            s.push_str(p);
        }
        s
    }

    /// Filhos ordenados pelo espaço alocado, do maior para o menor.
    pub fn largest_children(&self, id: NodeId, n: usize) -> Vec<NodeId> {
        let mut v: Vec<NodeId> = self.children(id).collect();
        v.sort_unstable_by(|a, b| {
            self.tot[*b as usize]
                .allocated
                .cmp(&self.tot[*a as usize].allocated)
        });
        v.truncate(n);
        v
    }

    /// Maiores arquivos da subárvore inteira.
    pub fn largest_files(&self, n: usize) -> Vec<NodeId> {
        use std::cmp::Reverse;
        use std::collections::BinaryHeap;
        if n == 0 {
            return Vec::new();
        }
        let mut heap: BinaryHeap<Reverse<(u64, NodeId)>> = BinaryHeap::with_capacity(n + 1);
        for (i, node) in self.nodes.iter().enumerate() {
            if node.flags & (flags::DIR | flags::HARDLINK_DUP) != 0 {
                continue;
            }
            heap.push(Reverse((node.allocated, i as NodeId)));
            if heap.len() > n {
                heap.pop();
            }
        }
        let mut v: Vec<(u64, NodeId)> = heap.into_iter().map(|Reverse(x)| x).collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v.into_iter().map(|(_, id)| id).collect()
    }

    /// Memória ocupada pelo índice (capacidade reservada), em bytes.
    pub fn memory_bytes(&self) -> usize {
        self.nodes.capacity() * std::mem::size_of::<Node>()
            + self.tot.capacity() * std::mem::size_of::<Sums>()
            + self.names.capacity()
            + self
                .exact
                .iter()
                .map(|(_, n)| std::mem::size_of::<(NodeId, Box<[u16]>)>() + n.len() * 2)
                .sum::<usize>()
    }

    pub fn node_size() -> usize {
        std::mem::size_of::<Node>() + std::mem::size_of::<Sums>()
    }
}

pub struct Children<'a> {
    idx: &'a Index,
    next: NodeId,
}

impl Iterator for Children<'_> {
    type Item = NodeId;
    fn next(&mut self) -> Option<NodeId> {
        if self.next == NONE {
            return None;
        }
        let id = self.next;
        self.next = self.idx.nodes[id as usize].next_sibling;
        Some(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(key: u64, parent: u64, name: &str, dir: bool, size: u64) -> (String, EntryMeta) {
        (
            name.to_string(),
            EntryMeta {
                key,
                parent_key: parent,
                flags: if dir { flags::DIR } else { 0 },
                logical: size,
                allocated: size.div_ceil(4096) * 4096,
                ..Default::default()
            },
        )
    }

    fn add(b: &mut IndexBuilder, x: (String, EntryMeta)) {
        b.push(&x.0, x.1);
    }

    #[test]
    fn aggregates_out_of_order_entries() {
        let mut b = IndexBuilder::new(5, "C:");
        add(&mut b, e(30, 20, "b.bin", false, 5000));
        add(&mut b, e(20, 5, "Users", true, 0));
        add(&mut b, e(31, 20, "a.txt", false, 10));
        add(&mut b, e(40, 5, "pagefile.sys", false, 8192));
        let idx = b.finish();
        let users = idx.lookup(["Users"]).unwrap();
        assert_eq!(
            idx.totals(users),
            Totals {
                logical: 5010,
                allocated: 12288,
                files: 2
            }
        );
        assert_eq!(
            idx.totals(Index::ROOT),
            Totals {
                logical: 13202,
                allocated: 20480,
                files: 3
            }
        );
        assert_eq!(
            idx.path(idx.lookup(["Users", "b.bin"]).unwrap(), '\\'),
            "C:\\Users\\b.bin"
        );
        assert_eq!(idx.stats().orphans, 0);
    }

    #[test]
    fn hard_links_counted_once() {
        let mut b = IndexBuilder::new(0, "root");
        add(&mut b, e(1, 0, "WinSxS", true, 0));
        add(&mut b, e(2, 0, "System32", true, 0));
        let mut a = e(3, 1, "x.dll", false, 1_000_000);
        a.1.file_id = Some(99);
        let mut c = e(4, 2, "x.dll", false, 1_000_000);
        c.1.file_id = Some(99);
        add(&mut b, a);
        add(&mut b, c);
        let idx = b.finish();
        assert_eq!(idx.totals(Index::ROOT).logical, 1_000_000);
        assert_eq!(idx.totals(Index::ROOT).files, 1);
        assert_eq!(idx.stats().hardlink_dups, 1);
        let dup = idx.lookup(["System32", "x.dll"]).unwrap();
        assert!(idx.flags(dup) & flags::HARDLINK_DUP != 0);
        // O nome duplicado continua visível com seu tamanho próprio.
        assert_eq!(idx.own_size(dup).0, 1_000_000);
    }

    #[test]
    fn missing_parent_goes_to_orphans() {
        let mut b = IndexBuilder::new(0, "root");
        add(&mut b, e(1, 777, "lost", true, 0));
        add(&mut b, e(2, 1, "f", false, 100));
        let idx = b.finish();
        assert_eq!(idx.stats().orphans, 1);
        assert_eq!(idx.totals(Index::ROOT).logical, 100);
        let lost = idx.lookup(["<sem pasta pai>", "lost", "f"]);
        assert!(lost.is_some());
    }

    #[test]
    fn parent_cycle_does_not_hang_or_lose_sizes() {
        let mut b = IndexBuilder::new(0, "root");
        add(&mut b, e(1, 2, "a", true, 0));
        add(&mut b, e(2, 1, "b", true, 0));
        add(&mut b, e(3, 1, "f", false, 50));
        add(&mut b, e(4, 4, "self", true, 0));
        let idx = b.finish();
        assert_eq!(idx.totals(Index::ROOT).logical, 50);
        assert!(idx.stats().cycle_nodes + idx.stats().orphans >= 3);
    }

    #[test]
    fn duplicate_keys_ignored() {
        let mut b = IndexBuilder::new(0, "root");
        add(&mut b, e(1, 0, "a", false, 10));
        add(&mut b, e(1, 0, "a2", false, 10));
        let idx = b.finish();
        assert_eq!(idx.stats().duplicate_keys, 1);
        assert_eq!(idx.totals(Index::ROOT).logical, 10);
    }

    #[test]
    fn adjustments_and_flags_apply() {
        let mut b = IndexBuilder::new(0, "root");
        add(&mut b, e(1, 0, "big", false, 10));
        add(&mut b, e(2, 0, "denied", true, 0));
        b.adjust_size(1, 90, 4096);
        b.add_flags(2, flags::ACCESS_DENIED);
        let idx = b.finish();
        assert_eq!(idx.totals(Index::ROOT).logical, 100);
        assert!(idx.flags(idx.lookup(["denied"]).unwrap()) & flags::ACCESS_DENIED != 0);
    }

    #[test]
    fn largest_queries() {
        let mut b = IndexBuilder::new(0, "root");
        add(&mut b, e(1, 0, "d", true, 0));
        for i in 0..10u64 {
            add(
                &mut b,
                e(10 + i, 1, &format!("f{i}"), false, (i + 1) * 10_000),
            );
        }
        add(&mut b, e(2, 0, "small", false, 1));
        let idx = b.finish();
        let top = idx.largest_files(3);
        assert_eq!(
            top.iter().map(|&i| idx.name(i)).collect::<Vec<_>>(),
            ["f9", "f8", "f7"]
        );
        assert_eq!(idx.name(idx.largest_children(Index::ROOT, 1)[0]), "d");
    }

    #[test]
    fn append_merges_thread_local_builders() {
        let mut main = IndexBuilder::new(0, "root");
        let mut t1 = IndexBuilder::new(0, "");
        let mut t2 = IndexBuilder::new(0, "");
        t1.push("pasta", e(1, 0, "", true, 0).1);
        t2.push("arquivo.bin", e(2, 1, "", false, 500).1);
        t2.add_flags(0, flags::ACCESS_DENIED);
        main.append(t1);
        main.append(t2);
        let idx = main.finish();
        let f = idx.lookup(["pasta", "arquivo.bin"]).unwrap();
        assert_eq!(idx.name(f), "arquivo.bin");
        assert_eq!(idx.totals(Index::ROOT).logical, 500);
        assert!(idx.flags(Index::ROOT) & flags::ACCESS_DENIED != 0);
    }

    #[test]
    fn sparse_and_dense_keys_mix() {
        let mut b = IndexBuilder::new(5, "C:");
        add(&mut b, e(1 << 50, 5, "longe", true, 0));
        add(&mut b, e(7, 1 << 50, "perto.bin", false, 10));
        let idx = b.finish();
        assert!(idx.lookup(["longe", "perto.bin"]).is_some());
    }

    /// ReFS: IDs de 128 bits com os mesmos 64 bits baixos são arquivos diferentes.
    #[test]
    fn wide_file_ids_are_not_truncated() {
        let low = 7u128;
        let id_a = (1u128 << 64) | low;
        let id_b = (2u128 << 64) | low;
        let mut b = IndexBuilder::new(0, "R:");
        let mut t1 = IndexBuilder::new(0, "");
        let push = |b: &mut IndexBuilder, key, name, id| {
            let (n, mut m) = e(key, 0, name, false, 1000);
            m.file_id = Some(id);
            b.push(&n, m);
        };
        push(&mut b, 1, "a.bin", id_a);
        push(&mut b, 2, "b.bin", id_b); // mesmo baixo, outro alto: outro arquivo
        push(&mut t1, 3, "a-link.bin", id_a); // hard link de a.bin, vindo de outra thread
        push(&mut t1, 4, "c.bin", low); // ID estreito com o mesmo valor baixo
        b.append(t1);
        let idx = b.finish();
        assert_eq!(idx.stats().hardlink_dups, 1);
        assert_eq!(idx.totals(Index::ROOT).logical, 3000);
        let link = idx.lookup(["a-link.bin"]).unwrap();
        assert_ne!(idx.flags(link) & flags::HARDLINK_DUP, 0);
    }

    /// Nome com surrogate solto: exibição com U+FFFD, nome exato preservado,
    /// inclusive vindo de outra thread e no caminho completo.
    #[test]
    fn exact_names_survive_lossy_display() {
        let bad: Vec<u16> = vec![0x61, 0xD800, 0x62]; // "a", surrogate solto, "b"
        let display = String::from_utf16_lossy(&bad);
        let mut b = IndexBuilder::new(0, "C:");
        let (n, m) = e(1, 0, "pasta", true, 0);
        b.push(&n, m);
        let (_, m) = e(2, 1, "", false, 10);
        b.push_exact(&display, &bad, m);
        let mut t = IndexBuilder::new(0, "");
        let (n, m) = e(3, 1, "normal.txt", false, 5);
        t.push(&n, m);
        let (_, m) = e(4, 0, "", false, 7);
        t.push_exact(&display, &bad, m);
        let (_, m) = e(2, 0, "", false, 7); // chave repetida: descartada sem desalinhar
        t.push_exact("dup", &[0xDC00], m);
        b.append(t);
        let idx = b.finish();

        let f = idx.lookup(["pasta", display.as_str()]).unwrap();
        assert_ne!(idx.flags(f) & flags::NAME_LOSSY, 0);
        assert_eq!(idx.exact_name(f), Some(&bad[..]));
        let normal = idx.lookup(["pasta", "normal.txt"]).unwrap();
        assert_eq!(idx.exact_name(normal), None);
        let root_level = idx
            .children(Index::ROOT)
            .find(|&c| idx.name(c) == display && !idx.is_dir(c))
            .unwrap();
        assert_eq!(idx.exact_name(root_level), Some(&bad[..]));
        assert_eq!(idx.stats().duplicate_keys, 1);

        let mut want: Vec<u16> = "C:\\pasta\\".encode_utf16().collect();
        want.extend_from_slice(&bad);
        assert_eq!(idx.path_wide(f, b'\\' as u16), want);
    }

    #[test]
    fn node_is_compact() {
        // Orçamento da Fase 1: até 100 bytes por entrada, incluindo o nome.
        assert!(
            Index::node_size() <= 64,
            "node+totals = {}",
            Index::node_size()
        );
        // Pico da construção: entrada pendente + nó + chave densa.
        assert_eq!(std::mem::size_of::<Pending>(), 56);
    }
}
