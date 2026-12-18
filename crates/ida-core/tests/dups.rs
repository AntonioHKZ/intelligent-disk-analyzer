//! Duplicados (Fase 4, etapa 3): funil com leitor simulado, filtros das
//! candidatas e a leitura de verdade (SHA-256 do Windows) em arquivos
//! temporários.

use std::collections::HashMap;
use std::hash::{Hash, Hasher as _};
use std::sync::atomic::{AtomicBool, Ordering};

use ida_classify::{Category, Claim, Confidence, Evidence, Layer, Safety, Scope};
use ida_core::dups::{self, Candidate, Hasher, Progress, EDGE, MIN_SIZE};
use ida_index::{flags, EntryMeta, IndexBuilder};

/// Arquivos em memória; o "hash" é o da biblioteca padrão, repetido.
struct Memoria {
    arquivos: HashMap<String, Vec<u8>>,
    lidos_inteiros: Vec<String>,
}

fn resumo(b: &[u8]) -> [u8; 32] {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    b.hash(&mut h);
    let v = h.finish().to_le_bytes();
    let mut out = [0u8; 32];
    for (i, x) in out.iter_mut().enumerate() {
        *x = v[i % 8];
    }
    out
}

impl Hasher for Memoria {
    fn partial(&mut self, path: &str, size: u64) -> Result<[u8; 32], String> {
        let b = self.arquivos.get(path).ok_or("em uso")?;
        let e = EDGE as usize;
        let mut v = size.to_le_bytes().to_vec();
        v.extend_from_slice(&b[..e.min(b.len())]);
        v.extend_from_slice(&b[b.len().saturating_sub(e)..]);
        Ok(resumo(&v))
    }
    fn full(&mut self, path: &str, _size: u64, cancel: &AtomicBool) -> Result<[u8; 32], String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("cancelado".into());
        }
        self.lidos_inteiros.push(path.to_owned());
        Ok(resumo(self.arquivos.get(path).ok_or("em uso")?))
    }
}

fn arquivo(semente: u8, tamanho: usize) -> Vec<u8> {
    (0..tamanho)
        .map(|i| (i as u8).wrapping_mul(31).wrapping_add(semente))
        .collect()
}

fn cand(node: u32, path: &str, size: usize) -> Candidate {
    Candidate {
        node,
        size: size as u64,
        path: path.into(),
    }
}

#[test]
fn funnel_groups_only_true_copies_and_reads_little() {
    let t = 2 * MIN_SIZE as usize;
    let a = arquivo(1, t);
    let mut meio = a.clone();
    meio[t / 2] ^= 0xFF; // mesmo começo e fim, meio diferente
    let mut mem = Memoria {
        arquivos: HashMap::from([
            ("A".into(), a.clone()),
            ("B".into(), a.clone()),
            ("C".into(), meio),
            ("D".into(), arquivo(9, t)), // mesmo tamanho, conteúdo diferente
            ("E".into(), arquivo(1, t + 1)), // tamanho único (não chega ao funil)
        ]),
        lidos_inteiros: Vec::new(),
    };
    let cands = vec![
        cand(1, "A", t),
        cand(2, "B", t),
        cand(3, "C", t),
        cand(4, "D", t),
        cand(5, "X", t),
    ];
    let p = Progress::default();
    let out = dups::find(cands, &mut mem, &AtomicBool::new(false), &p).unwrap();
    assert_eq!(out.groups.len(), 1);
    assert_eq!(out.groups[0].nodes, [1, 2]);
    assert_eq!(out.groups[0].reclaimable(), t as u64);
    assert_eq!(out.unreadable, 1, "X não pôde ser lido");
    // D saiu no hash parcial; só A, B e C foram lidos inteiros.
    let mut lidos = mem.lidos_inteiros.clone();
    lidos.sort();
    assert_eq!(lidos, ["A", "B", "C"]);
    assert_eq!(p.stage.load(Ordering::Relaxed), 2);
}

#[test]
fn cancel_stops_the_funnel() {
    let t = MIN_SIZE as usize;
    let mut mem = Memoria {
        arquivos: HashMap::from([("A".into(), arquivo(1, t)), ("B".into(), arquivo(1, t))]),
        lidos_inteiros: Vec::new(),
    };
    let r = dups::find(
        vec![cand(1, "A", t), cand(2, "B", t)],
        &mut mem,
        &AtomicBool::new(true),
        &Progress::default(),
    );
    assert_eq!(r, Err(dups::Cancelled));
}

#[test]
fn candidates_skip_cloud_links_small_and_software() {
    let mb = MIN_SIZE;
    let mut b = IndexBuilder::new(0, "C:");
    let mut put = |key, parent, name: &str, f: u16, size: u64| {
        b.push(
            name,
            EntryMeta {
                key,
                parent_key: parent,
                flags: f,
                logical: size,
                allocated: size,
                ..Default::default()
            },
        );
    };
    put(1, 0, "Users", flags::DIR, 0);
    put(2, 1, "a.iso", 0, 5 * mb);
    put(3, 1, "b.iso", 0, 5 * mb);
    put(4, 1, "nuvem.iso", flags::CLOUD, 5 * mb);
    put(5, 1, "atalho.iso", flags::REPARSE, 5 * mb);
    put(6, 1, "pequeno1", 0, mb / 2);
    put(7, 1, "pequeno2", 0, mb / 2);
    put(8, 1, "sozinho.bin", 0, 7 * mb);
    put(9, 0, "Jogo", flags::DIR, 0);
    put(10, 9, "c.iso", 0, 5 * mb);
    let idx = b.finish();
    let jogo = idx.lookup(["Jogo"]).unwrap();
    let cl = ida_classify::classify(
        &idx,
        vec![Claim {
            node: jogo,
            scope: Scope::Subtree,
            category: Category::Game,
            safety: Safety::DoNotModify,
            owner: None,
            evidence: Evidence {
                layer: Layer::Provider,
                confidence: Confidence::High,
                what: "x".into(),
                source: "x".into(),
            },
        }],
    );
    let c = dups::candidates(&idx, &cl.categories(&idx));
    let mut nomes: Vec<&str> = c.iter().map(|x| idx.name(x.node)).collect();
    nomes.sort();
    assert_eq!(nomes, ["a.iso", "b.iso"]);
    assert_eq!(c[0].path, format!("C:\\Users\\{}", idx.name(c[0].node)));
}

/// A leitura de verdade: SHA-256 do Windows em arquivos temporários.
#[cfg(windows)]
#[test]
fn real_files_with_windows_sha256() {
    use ida_core::conteudo::Sha256Files;
    let dir = std::env::temp_dir().join(format!("ida-dups-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let t = 3 * MIN_SIZE as usize + 123;
    let a = arquivo(3, t);
    let mut meio = a.clone();
    meio[t / 2] ^= 1;
    let p = |n: &str| dir.join(n).to_string_lossy().into_owned();
    std::fs::write(dir.join("a"), &a).unwrap();
    std::fs::write(dir.join("b"), &a).unwrap();
    std::fs::write(dir.join("c"), &meio).unwrap();
    std::fs::write(dir.join("abc"), b"abc").unwrap();
    let mut h = Sha256Files::default();
    let nao = AtomicBool::new(false);
    // Vetor conhecido do SHA-256.
    let abc = h.full(&p("abc"), 3, &nao).unwrap();
    assert_eq!(
        abc.iter().map(|b| format!("{b:02x}")).collect::<String>(),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let (pa, pc) = (
        h.partial(&p("a"), t as u64).unwrap(),
        h.partial(&p("c"), t as u64).unwrap(),
    );
    assert_eq!(pa, pc, "começo e fim iguais");
    assert_eq!(
        h.full(&p("a"), t as u64, &nao).unwrap(),
        h.full(&p("b"), t as u64, &nao).unwrap()
    );
    assert_ne!(
        h.full(&p("a"), t as u64, &nao).unwrap(),
        h.full(&p("c"), t as u64, &nao).unwrap()
    );
    assert!(
        h.full(&p("a"), t as u64, &AtomicBool::new(true)).is_err(),
        "cancelado"
    );
    assert!(h.partial(&p("nao-existe"), 1).is_err());
    // O funil inteiro com a leitura de verdade.
    let cands = vec![
        cand(1, &p("a"), t),
        cand(2, &p("b"), t),
        cand(3, &p("c"), t),
    ];
    let out = dups::find(cands, &mut h, &nao, &Progress::default()).unwrap();
    assert_eq!(out.groups.len(), 1);
    assert_eq!(out.groups[0].nodes, [1, 2]);
    std::fs::remove_dir_all(dir).ok();
}
