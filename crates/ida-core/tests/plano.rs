//! Plano em simulação (Fase 5, etapa 1; ADR 0015): cada validador recusa o
//! que deve recusar. Com disco simulado e, no Windows, com arquivos e uma
//! junção de verdade (o ataque "pasta trocada depois da análise").

use std::collections::HashMap;

use ida_classify::{Claim, Confidence, Evidence, Layer, Safety, Scope};
use ida_core::plano::*;
use ida_index::{flags, EntryMeta, Index, IndexBuilder};

const GB: u64 = 1_000_000_000;
const T: u64 = 133_000_000_000_000_000; // um FILETIME qualquer

struct Disco {
    itens: HashMap<String, Live>,
    lixeira: Bin,
}

impl Probe for Disco {
    fn live(&self, path: &str) -> Result<Live, String> {
        self.itens
            .get(path)
            .cloned()
            .ok_or_else(|| "não existe".into())
    }
    fn bin(&self, _drive: char) -> Bin {
        self.lixeira.clone()
    }
}

/// (chave, mãe, nome, pasta?, bytes, marcas)
fn indice() -> Index {
    let mut b = IndexBuilder::new(0, "C:");
    for (key, parent, name, dir, size, f) in [
        (1, 0, "Users", true, 0, 0),
        (2, 1, "ana", true, 0, 0),
        (3, 2, "Downloads", true, 0, 0),
        (4, 3, "a.iso", false, 5 * GB, 0),
        (5, 3, "b.iso", false, GB, 0),
        (6, 2, "OneDrive", true, 0, 0),
        (7, 6, "doc.pdf", false, GB, flags::CLOUD),
        (8, 2, "Projetos", true, 0, 0),
        (9, 8, "Importante", true, 0, 0),
        (10, 9, "x.bin", false, GB, 0),
        (11, 0, "Windows", true, 0, 0),
        (12, 11, "y.dll", false, GB, 0),
    ] {
        b.push(
            name,
            EntryMeta {
                key,
                parent_key: parent,
                flags: f | if dir { flags::DIR } else { 0 },
                logical: size,
                allocated: size,
                modified: T,
                ..Default::default()
            },
        );
    }
    b.finish()
}

fn protegido(idx: &Index, p: &[&str], s: Safety) -> Claim {
    Claim {
        node: idx.lookup(p.iter().copied()).unwrap(),
        scope: Scope::Subtree,
        category: ida_classify::Category::System,
        safety: s,
        owner: None,
        evidence: Evidence {
            layer: Layer::BuiltIn,
            confidence: Confidence::High,
            what: "Pasta do Windows".into(),
            source: "x".into(),
        },
    }
}

fn disco(idx: &Index) -> Disco {
    let mut itens = HashMap::new();
    for n in 1..idx.len() as u32 {
        let p = idx.path(n, '\\');
        itens.insert(
            p.clone(),
            Live {
                dir: idx.is_dir(n),
                size: idx.own_size(n).0,
                modified: T,
                attrs: if idx.is_dir(n) { 0x10 } else { 0x20 },
                links: 1,
                file_id: n as u128,
                final_path: p,
                long_path: String::new(),
                detour: None,
            },
        );
    }
    Disco {
        itens,
        lixeira: Bin::default(),
    }
}

fn checagem(r: &ItemResult, c: Check) -> &CheckResult {
    r.checks.iter().find(|x| x.check == c).unwrap()
}

#[test]
fn a_clean_item_passes_with_its_real_gain() {
    let idx = indice();
    let cl = ida_classify::classify(&idx, Vec::new());
    let a = idx.lookup(["Users", "ana", "Downloads", "a.iso"]).unwrap();
    let r = simulate(&idx, &cl, &[a], &disco(&idx));
    assert!(r[0].ok, "{:?}", r[0].checks);
    assert_eq!(r[0].gain, 5 * GB);
    // O validador 5 (em uso) não existe na simulação: 7 validadores.
    assert_eq!(r[0].checks.len(), 7);
}

#[test]
fn every_validator_refuses_what_it_should() {
    let idx = indice();
    let at = |p: &[&str]| idx.lookup(p.iter().copied()).unwrap();
    let cl = ida_classify::classify(
        &idx,
        vec![
            protegido(&idx, &["Windows"], Safety::Protected),
            protegido(
                &idx,
                &["Users", "ana", "Projetos", "Importante"],
                Safety::DoNotModify,
            ),
        ],
    );
    let (a, b) = (
        at(&["Users", "ana", "Downloads", "a.iso"]),
        at(&["Users", "ana", "Downloads", "b.iso"]),
    );
    let downloads = at(&["Users", "ana", "Downloads"]);

    // 1. Alterado desde a análise.
    let mut d = disco(&idx);
    d.itens.get_mut(&idx.path(a, '\\')).unwrap().size += 1;
    let r = simulate(&idx, &cl, &[a], &d);
    assert!(!checagem(&r[0], Check::SameItem).ok && !r[0].ok && r[0].gain == 0);
    // ...ou sumiu.
    let mut d = disco(&idx);
    d.itens.remove(&idx.path(a, '\\'));
    assert!(!checagem(&simulate(&idx, &cl, &[a], &d)[0], Check::SameItem).ok);

    // 2. Uma pasta do caminho virou junção, ou o Windows abriu outro lugar.
    let mut d = disco(&idx);
    d.itens.get_mut(&idx.path(a, '\\')).unwrap().detour = Some(r"C:\Users\ana\Downloads".into());
    assert!(!checagem(&simulate(&idx, &cl, &[a], &d)[0], Check::NoDetour).ok);
    let mut d = disco(&idx);
    d.itens.get_mut(&idx.path(a, '\\')).unwrap().final_path = r"C:\Windows\y.dll".into();
    assert!(!checagem(&simulate(&idx, &cl, &[a], &d)[0], Check::NoDetour).ok);

    // Nome curto (8.3) no caminho pedido, como `RUNNER~1` no CI: o Windows abre o
    // nome longo. Se o caminho pedido expandido é o que foi aberto, passa...
    let mut d = disco(&idx);
    let l = d.itens.get_mut(&idx.path(a, '\\')).unwrap();
    l.final_path = r"C:\Users\ana-nome-longo\Downloads\a.iso".into();
    l.long_path = r"C:\Users\ana-nome-longo\Downloads\a.iso".into();
    assert!(checagem(&simulate(&idx, &cl, &[a], &d)[0], Check::NoDetour).ok);
    // ...se o Windows abriu outro lugar que não o caminho expandido, não passa.
    let mut d = disco(&idx);
    let l = d.itens.get_mut(&idx.path(a, '\\')).unwrap();
    l.final_path = r"C:\Windows\y.dll".into();
    l.long_path = r"C:\Users\ana-nome-longo\Downloads\a.iso".into();
    assert!(!checagem(&simulate(&idx, &cl, &[a], &d)[0], Check::NoDetour).ok);

    // 3. Protegido, ou uma pasta que contém algo que não se deve modificar.
    let r = simulate(&idx, &cl, &[at(&["Windows", "y.dll"])], &disco(&idx));
    assert!(!checagem(&r[0], Check::NotProtected).ok);
    let r = simulate(
        &idx,
        &cl,
        &[at(&["Users", "ana", "Projetos"])],
        &disco(&idx),
    );
    let c = checagem(&r[0], Check::NotProtected);
    assert!(!c.ok && c.note.contains("Importante"), "{}", c.note);

    // 4. Nuvem: pelo índice (dentro da pasta) ou pelos atributos de agora.
    let r = simulate(
        &idx,
        &cl,
        &[at(&["Users", "ana", "OneDrive"])],
        &disco(&idx),
    );
    assert!(!checagem(&r[0], Check::NotCloud).ok);
    let mut d = disco(&idx);
    d.itens.get_mut(&idx.path(b, '\\')).unwrap().attrs |= ATTR_RECALL_ON_DATA_ACCESS;
    assert!(!checagem(&simulate(&idx, &cl, &[b], &d)[0], Check::NotCloud).ok);

    // 6. Lixeira que apaga na hora, ou pequena demais.
    let mut d = disco(&idx);
    d.lixeira = Bin {
        nuke: true,
        max_bytes: None,
    };
    assert!(!checagem(&simulate(&idx, &cl, &[b], &d)[0], Check::BinFits).ok);
    let mut d = disco(&idx);
    d.lixeira = Bin {
        nuke: false,
        max_bytes: Some(2 * GB),
    };
    let r = simulate(&idx, &cl, &[a, b], &d);
    assert!(
        !checagem(&r[0], Check::BinFits).ok,
        "5 GB não cabem em 2 GB"
    );
    assert!(checagem(&r[1], Check::BinFits).ok);

    // 7. Item que já entra junto com a pasta: não conta duas vezes.
    let r = simulate(&idx, &cl, &[downloads, a], &disco(&idx));
    assert!(r[0].ok);
    assert!(!checagem(&r[1], Check::InsidePlan).ok);
    assert_eq!(r.iter().map(|x| x.gain).sum::<u64>(), 6 * GB);

    // 8. Hard link: passa, mas não promete espaço.
    let mut d = disco(&idx);
    d.itens.get_mut(&idx.path(b, '\\')).unwrap().links = 2;
    let r = simulate(&idx, &cl, &[b], &d);
    assert!(r[0].ok);
    assert_eq!(r[0].gain, 0);
    assert!(!checagem(&r[0], Check::HonestGain).note.is_empty());

    // A raiz nunca entra.
    assert!(simulate(&idx, &cl, &[Index::ROOT], &disco(&idx)).is_empty());
}

/// O ataque de verdade: depois da análise, a pasta é trocada por uma junção
/// que aponta para outro lugar com um arquivo de mesmo nome.
#[cfg(windows)]
#[test]
fn real_junction_swap_after_the_scan_is_refused() {
    use ida_scan::{scan, Backend, ScanControl, ScanOptions};
    let base = std::env::temp_dir().join(format!("ida-plano-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let pasta = base.join("Downloads");
    let outro = base.join("Sistema");
    std::fs::create_dir_all(&pasta).unwrap();
    std::fs::create_dir_all(&outro).unwrap();
    std::fs::write(pasta.join("a.iso"), vec![7u8; 4096]).unwrap();
    std::fs::write(outro.join("a.iso"), vec![7u8; 4096]).unwrap();

    let o = scan(
        &base,
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap();
    let idx = o.index;
    let cl = ida_classify::classify(&idx, Vec::new());
    let a = idx.lookup(["Downloads", "a.iso"]).unwrap();
    let real = ida_core::vivo::Disco;

    // Antes da troca: o arquivo passa nos validadores de caminho e de identidade.
    let r = simulate(&idx, &cl, &[a], &real);
    assert!(checagem(&r[0], Check::NoDetour).ok, "{:?}", r[0].checks);
    assert!(checagem(&r[0], Check::SameItem).ok, "{:?}", r[0].checks);

    // A troca: Downloads vira junção para Sistema.
    std::fs::remove_dir_all(&pasta).unwrap();
    let st = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&pasta)
        .arg(&outro)
        .output()
        .unwrap();
    assert!(
        st.status.success(),
        "mklink /J: {}",
        String::from_utf8_lossy(&st.stderr)
    );
    let r = simulate(&idx, &cl, &[a], &real);
    let c = checagem(&r[0], Check::NoDetour);
    assert!(!c.ok && !r[0].ok && r[0].gain == 0, "{:?}", r[0].checks);

    // Arquivo alterado depois da análise.
    std::fs::remove_dir(&pasta).unwrap(); // remove só a junção
    std::fs::create_dir_all(&pasta).unwrap();
    std::fs::write(pasta.join("a.iso"), vec![7u8; 5000]).unwrap();
    let r = simulate(&idx, &cl, &[a], &real);
    assert!(!checagem(&r[0], Check::SameItem).ok, "{:?}", r[0].checks);
    std::fs::remove_dir_all(&base).ok();
}
