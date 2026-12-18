//! Formato binário do índice, para gravar snapshots (Fase 1).
//!
//! Guarda só o essencial de cada nó (pai, nome, atributos, tamanhos próprios,
//! data); listas de filhos, totais e contagens são recalculados na leitura, o
//! que deixa o arquivo menor e impede totais inconsistentes com a árvore.
//!
//! A leitura trata o arquivo como não confiável: confere assinatura, versão,
//! soma de verificação, limites, UTF-8 dos nomes e a forma da árvore (sem
//! ciclos, todo nó alcançável). Arquivo corrompido vira `Err`, nunca pânico.
//!
//! Layout v1 (little-endian):
//! ```text
//! 0   "IDAINDEX"                         assinatura
//! 8   u32 versão (1)
//! 12  u32 nós
//! 16  u64 bytes de nomes
//! 24  u32 nomes exatos
//! 28  u32 reservado (0)
//! 32  5 × u64 estatísticas de construção
//! 72  nós × 32 bytes: u32 pai, u16 bytes do nome, u16 atributos,
//!                     u64 lógico, u64 alocado, u64 modificação
//! ..  nomes em UTF-8, na ordem dos nós
//! ..  nomes exatos: u32 nó, u16 unidades, unidades UTF-16
//! fim u64 FNV-1a de tudo o que vem antes
//! ```

use std::fmt;

use crate::{aggregate, flags, link, reachable, BuildStats, Index, Node, NodeId, NONE};

const MAGIC: &[u8; 8] = b"IDAINDEX";
const VERSION: u32 = 1;
const HEADER: usize = 72;
const NODE: usize = 32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotError {
    TooShort,
    BadMagic,
    UnsupportedVersion(u32),
    /// A soma de verificação não confere: arquivo truncado ou alterado.
    Checksum,
    /// Estrutura inválida apesar da soma correta (gravador com defeito).
    Corrupt(&'static str),
}

impl fmt::Display for SnapshotError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SnapshotError::TooShort => f.write_str("snapshot curto demais"),
            SnapshotError::BadMagic => f.write_str("não é um snapshot do índice"),
            SnapshotError::UnsupportedVersion(v) => {
                write!(f, "versão {v} de snapshot não suportada")
            }
            SnapshotError::Checksum => f.write_str("soma de verificação não confere"),
            SnapshotError::Corrupt(m) => write!(f, "snapshot inválido: {m}"),
        }
    }
}

impl std::error::Error for SnapshotError {}

fn fnv1a(data: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in data {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

struct Reader<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], SnapshotError> {
        let end = self.pos.checked_add(n).ok_or(SnapshotError::TooShort)?;
        let s = self.b.get(self.pos..end).ok_or(SnapshotError::TooShort)?;
        self.pos = end;
        Ok(s)
    }
    fn u16(&mut self) -> Result<u16, SnapshotError> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, SnapshotError> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, SnapshotError> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
}

impl Index {
    /// Serializa o índice (formato v1).
    pub fn encode(&self) -> Vec<u8> {
        let n = self.nodes.len();
        let names_len: usize = (0..n).map(|i| self.name(i as NodeId).len()).sum();
        let exact_bytes: usize = self.exact.iter().map(|(_, w)| 6 + w.len() * 2).sum();
        let mut out = Vec::with_capacity(HEADER + n * NODE + names_len + exact_bytes + 8);
        out.extend_from_slice(MAGIC);
        out.extend_from_slice(&VERSION.to_le_bytes());
        out.extend_from_slice(&(n as u32).to_le_bytes());
        out.extend_from_slice(&(names_len as u64).to_le_bytes());
        out.extend_from_slice(&(self.exact.len() as u32).to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        let s = self.stats;
        for v in [
            s.entries,
            s.orphans,
            s.cycle_nodes,
            s.duplicate_keys,
            s.hardlink_dups,
        ] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        for node in &self.nodes {
            out.extend_from_slice(&node.parent.to_le_bytes());
            out.extend_from_slice(&node.name_len.to_le_bytes());
            out.extend_from_slice(&node.flags.to_le_bytes());
            out.extend_from_slice(&node.logical.to_le_bytes());
            out.extend_from_slice(&node.allocated.to_le_bytes());
            out.extend_from_slice(&node.modified.to_le_bytes());
        }
        for i in 0..n {
            out.extend_from_slice(self.name(i as NodeId).as_bytes());
        }
        for (id, w) in &self.exact {
            out.extend_from_slice(&id.to_le_bytes());
            out.extend_from_slice(&(w.len() as u16).to_le_bytes());
            for u in w.iter() {
                out.extend_from_slice(&u.to_le_bytes());
            }
        }
        let sum = fnv1a(&out);
        out.extend_from_slice(&sum.to_le_bytes());
        out
    }

    /// Lê um índice serializado por `encode`, validando tudo.
    pub fn decode(bytes: &[u8]) -> Result<Index, SnapshotError> {
        if bytes.len() < HEADER + 8 {
            return Err(SnapshotError::TooShort);
        }
        if &bytes[..8] != MAGIC {
            return Err(SnapshotError::BadMagic);
        }
        let (body, sum) = bytes.split_at(bytes.len() - 8);
        let mut r = Reader { b: body, pos: 8 };
        let version = r.u32()?;
        if version != VERSION {
            return Err(SnapshotError::UnsupportedVersion(version));
        }
        if fnv1a(body) != u64::from_le_bytes(sum.try_into().unwrap()) {
            return Err(SnapshotError::Checksum);
        }
        let n = r.u32()? as usize;
        let names_len = usize::try_from(r.u64()?).map_err(|_| SnapshotError::TooShort)?;
        let exact_count = r.u32()? as usize;
        r.u32()?;
        let mut st = [0u64; 5];
        for v in &mut st {
            *v = r.u64()?;
        }
        if n == 0 || n >= NONE as usize {
            return Err(SnapshotError::Corrupt("número de nós"));
        }
        // Limites antes de alocar: o arquivo precisa conter o que declara.
        let need = n
            .checked_mul(NODE)
            .and_then(|x| x.checked_add(names_len))
            .ok_or(SnapshotError::TooShort)?;
        if body.len() - r.pos < need {
            return Err(SnapshotError::TooShort);
        }

        let mut nodes = Vec::with_capacity(n);
        let mut off = 0u64;
        for _ in 0..n {
            let parent = r.u32()?;
            let name_len = r.u16()?;
            let fl = r.u16()?;
            nodes.push(Node {
                parent,
                first_child: NONE,
                next_sibling: NONE,
                name_off: u32::try_from(off).map_err(|_| SnapshotError::Corrupt("nomes"))?,
                name_len,
                flags: fl,
                files: 0,
                logical: r.u64()?,
                allocated: r.u64()?,
                modified: r.u64()?,
            });
            off += u64::from(name_len);
        }
        if off != names_len as u64 {
            return Err(SnapshotError::Corrupt("tamanho dos nomes"));
        }
        let names = std::str::from_utf8(r.take(names_len)?)
            .map_err(|_| SnapshotError::Corrupt("nome com UTF-8 inválido"))?
            .to_owned();
        for node in &nodes {
            let a = node.name_off as usize;
            let b = a + node.name_len as usize;
            if !names.is_char_boundary(a) || !names.is_char_boundary(b) {
                return Err(SnapshotError::Corrupt(
                    "nome cortado no meio de um caractere",
                ));
            }
        }

        let mut exact: Vec<(NodeId, Box<[u16]>)> = Vec::with_capacity(exact_count.min(n));
        for _ in 0..exact_count {
            let id = r.u32()?;
            let len = r.u16()? as usize;
            let raw = r.take(len.checked_mul(2).ok_or(SnapshotError::TooShort)?)?;
            let prev_ok = exact.last().map_or(true, |(p, _)| *p < id);
            let node = nodes
                .get(id as usize)
                .ok_or(SnapshotError::Corrupt("nome exato de nó inexistente"))?;
            if !prev_ok || len == 0 || node.flags & flags::NAME_LOSSY == 0 {
                return Err(SnapshotError::Corrupt("tabela de nomes exatos"));
            }
            let units: Box<[u16]> = raw
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            exact.push((id, units));
        }
        if r.pos != body.len() {
            return Err(SnapshotError::Corrupt("bytes sobrando"));
        }

        // Árvore: raiz sem pai; demais com pai válido; todos alcançáveis (sem ciclos).
        if nodes[0].parent != NONE {
            return Err(SnapshotError::Corrupt("raiz com pai"));
        }
        for (id, node) in nodes.iter().enumerate().skip(1) {
            let p = node.parent;
            if p == NONE || p as usize >= n || p as usize == id {
                return Err(SnapshotError::Corrupt("pai inválido"));
            }
        }
        for id in 1..n {
            let p = nodes[id].parent;
            link(&mut nodes, p, id as NodeId);
        }
        if reachable(&nodes).iter().any(|&seen| !seen) {
            return Err(SnapshotError::Corrupt("ciclo de pais"));
        }
        let tot = aggregate(&mut nodes);
        Ok(Index {
            nodes,
            names,
            tot,
            exact,
            stats: BuildStats {
                entries: st[0],
                orphans: st[1],
                cycle_nodes: st[2],
                duplicate_keys: st[3],
                hardlink_dups: st[4],
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EntryMeta, IndexBuilder};

    fn sample() -> Index {
        let mut b = IndexBuilder::new(5, "C:");
        let mut push = |key, parent, name: &str, dir, size, fid: Option<u128>| {
            b.push(
                name,
                EntryMeta {
                    key,
                    parent_key: parent,
                    flags: if dir { flags::DIR } else { 0 },
                    logical: size,
                    allocated: size.div_ceil(4096) * 4096,
                    file_id: fid,
                    modified: 133_000_000_000_000_000 + key,
                },
            );
        };
        push(10, 5, "Jogos", true, 0, None);
        push(11, 10, "Relatório ação 🎮.pak", false, 300_000, Some(77));
        push(12, 5, "link.pak", false, 300_000, Some(77)); // hard link
        push(13, 999, "sem pai.bin", false, 5, None); // órfão
        push(14, 10, "b.bin", false, 1, Some((3u128 << 64) | 9)); // ID largo
        let bad = [0x61u16, 0xD800];
        b.push_exact(
            &String::from_utf16_lossy(&bad),
            &bad,
            EntryMeta {
                key: 15,
                parent_key: 10,
                logical: 2,
                allocated: 4096,
                ..Default::default()
            },
        );
        b.finish()
    }

    fn err(b: &[u8]) -> SnapshotError {
        Index::decode(b).err().expect("deveria ser recusado")
    }

    fn same(a: &Index, b: &Index) {
        assert_eq!(a.len(), b.len());
        assert_eq!(a.stats(), b.stats());
        for i in 0..a.len() as NodeId {
            assert_eq!(a.name(i), b.name(i));
            assert_eq!(a.flags(i), b.flags(i));
            assert_eq!(a.parent(i), b.parent(i));
            assert_eq!(a.own_size(i), b.own_size(i));
            assert_eq!(a.modified(i), b.modified(i));
            assert_eq!(a.totals(i), b.totals(i));
            assert_eq!(a.exact_name(i), b.exact_name(i));
            assert_eq!(
                a.children(i).collect::<Vec<_>>(),
                b.children(i).collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn round_trip_keeps_everything() {
        let a = sample();
        assert_eq!(a.stats().orphans, 1);
        assert_eq!(a.stats().hardlink_dups, 1);
        let bytes = a.encode();
        let b = Index::decode(&bytes).unwrap();
        same(&a, &b);
        assert_eq!(b.encode(), bytes, "codificação determinística");
    }

    /// Recalcula a soma depois de mexer no corpo, para testar a validação estrutural.
    fn reseal(mut b: Vec<u8>) -> Vec<u8> {
        let n = b.len() - 8;
        let s = fnv1a(&b[..n]);
        b[n..].copy_from_slice(&s.to_le_bytes());
        b
    }

    fn node_field(b: &mut [u8], node: usize, off: usize, v: &[u8]) {
        let at = HEADER + node * NODE + off;
        b[at..at + v.len()].copy_from_slice(v);
    }

    #[test]
    fn rejects_corruption_with_clear_errors() {
        let good = sample().encode();
        assert_eq!(err(&good[..40]), SnapshotError::TooShort);
        let mut m = good.clone();
        m[0] = b'X';
        assert_eq!(err(&m), SnapshotError::BadMagic);
        let mut m = good.clone();
        m[8] = 9;
        assert_eq!(err(&m), SnapshotError::UnsupportedVersion(9));
        let mut m = good.clone();
        let last = m.len() - 20;
        m[last] ^= 1;
        assert_eq!(err(&m), SnapshotError::Checksum);

        // Ciclo: o nó 1 vira pai de si mesmo por meio do nó 2.
        let mut m = good.clone();
        node_field(&mut m, 1, 0, &2u32.to_le_bytes());
        node_field(&mut m, 2, 0, &1u32.to_le_bytes());
        assert!(matches!(
            Index::decode(&reseal(m)),
            Err(SnapshotError::Corrupt(_))
        ));
        // Pai fora dos limites.
        let mut m = good.clone();
        node_field(&mut m, 1, 0, &1000u32.to_le_bytes());
        assert!(matches!(
            Index::decode(&reseal(m)),
            Err(SnapshotError::Corrupt(_))
        ));
        // Raiz com pai.
        let mut m = good.clone();
        node_field(&mut m, 0, 0, &1u32.to_le_bytes());
        assert!(matches!(
            Index::decode(&reseal(m)),
            Err(SnapshotError::Corrupt(_))
        ));
        // Tamanho de nome que corta um caractere de vários bytes.
        let a = sample();
        let id = (0..a.len() as NodeId)
            .find(|&i| a.name(i).starts_with("Relat"))
            .unwrap() as usize;
        let mut m = good.clone();
        node_field(&mut m, id, 4, &6u16.to_le_bytes()); // "Relat" + 1 dos 2 bytes do "ó"
        node_field(
            &mut m,
            id + 1,
            4,
            &((a.name(id as NodeId + 1).len() + a.name(id as NodeId).len() - 6) as u16)
                .to_le_bytes(),
        );
        assert!(matches!(
            Index::decode(&reseal(m)),
            Err(SnapshotError::Corrupt(_))
        ));
    }

    /// Mutações aleatórias, com e sem soma recalculada: nunca pânico.
    #[test]
    fn random_mutations_never_panic() {
        let good = sample().encode();
        let mut seed: u64 = 0x2545_F491_4F6C_DD1D;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for i in 0..20_000 {
            let mut b = good.clone();
            for _ in 0..(next() % 6 + 1) {
                let at = (next() % b.len() as u64) as usize;
                b[at] = next() as u8;
            }
            if i % 3 == 0 {
                b.truncate((next() % b.len() as u64) as usize);
            }
            if b.len() >= 8 && i % 2 == 0 {
                b = reseal(b);
            }
            let _ = Index::decode(&b);
        }
    }
}
