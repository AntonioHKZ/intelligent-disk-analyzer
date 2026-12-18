//! Alertas com referência (Fase 4, etapa 2): cada um aparece só com a
//! referência e acima do limite; nenhum aparece sem referência.

use ida_classify::builtin::Context;
use ida_classify::{Category, Claim, Confidence, Evidence, Layer, Safety, Scope};
use ida_core::alerts::*;
use ida_index::{flags, EntryMeta, Index, IndexBuilder};
use ida_store::history::Point;

const GB: u64 = 1_000_000_000;
const DAY: u64 = 86_400;
const NOW: u64 = 1_797_000_000;

/// FILETIME de um instante Unix.
fn ft(unix: u64) -> u64 {
    (unix + 11_644_473_600) * 10_000_000
}

/// (chave, mãe, nome, pasta?, bytes, idade em dias)
fn build(entries: &[(u64, u64, &str, bool, u64, u64)]) -> Index {
    let mut b = IndexBuilder::new(0, "C:");
    for &(key, parent, name, dir, size, age) in entries {
        b.push(
            name,
            EntryMeta {
                key,
                parent_key: parent,
                flags: if dir { flags::DIR } else { 0 },
                logical: size,
                allocated: size,
                modified: ft(NOW - age * DAY),
                ..Default::default()
            },
        );
    }
    b.finish()
}

fn maquina() -> Index {
    maquina_com_winsxs(20 * GB)
}

fn maquina_com_winsxs(winsxs: u64) -> Index {
    build(&[
        (1, 0, "SteamLibrary", true, 0, 0),
        (2, 1, "Grande", true, 0, 0),
        (3, 2, "dados.pak", false, 30 * GB, 1),
        (4, 1, "Normal", true, 0, 0),
        (5, 4, "dados.pak", false, 30 * GB, 1),
        (6, 0, "Windows", true, 0, 0),
        (7, 6, "WinSxS", true, 0, 0),
        (8, 7, "pacotes.cab", false, winsxs, 1),
        (9, 0, "ProgramData", true, 0, 0),
        (10, 9, "Lixo", true, 0, 0),
        (11, 10, "x.bin", false, 2 * GB, 1),
        (12, 9, "Conhecido", true, 0, 0),
        (13, 12, "x.bin", false, 2 * GB, 1),
        (14, 9, "Pequeno", true, 0, 0),
        (15, 14, "x.bin", false, GB / 2, 1),
        (16, 0, "Users", true, 0, 0),
        (17, 16, "ana", true, 0, 0),
        (18, 17, "Videos", true, 0, 0),
        (19, 18, "ferias-2019.mp4", false, 8 * GB, 4 * 365),
        (20, 18, "ontem.mp4", false, 8 * GB, 1),
        (21, 18, "pequeno-antigo.mp4", false, GB / 10, 4 * 365),
        (22, 17, "AppData", true, 0, 0),
        (23, 22, "Local", true, 0, 0),
        (24, 23, "SemDono", true, 0, 0),
        (25, 24, "x.bin", false, 3 * GB, 1),
    ])
}

fn ctx() -> Context {
    Context {
        volume_root: true,
        system_volume: true,
        current_user: Some("ana".into()),
    }
}

#[test]
fn game_larger_than_declared_needs_both_margins() {
    let idx = maquina();
    let at = |p: &[&str]| idx.lookup(p.iter().copied()).unwrap();
    let games = [
        DeclaredGame {
            name: "Grande",
            launcher: "Steam",
            node: at(&["SteamLibrary", "Grande"]),
            declared: 20 * GB,
        },
        // 30 GB contra 28 GB declarados: menos de 25% acima.
        DeclaredGame {
            name: "Normal",
            launcher: "Steam",
            node: at(&["SteamLibrary", "Normal"]),
            declared: 28 * GB,
        },
    ];
    let a = larger_than_declared(&idx, &games);
    assert_eq!(a.len(), 1);
    assert_eq!(
        (a[0].label.as_str(), a[0].measured, a[0].reference),
        ("Grande", 30 * GB, Some(20 * GB))
    );
    assert_eq!(a[0].source, "Steam");
}

#[test]
fn above_the_rules_typical_range() {
    let idx = maquina();
    let pack = ida_rules::parse(
        "formato = 1\nversao = 1\nnome = \"t\"\ndata = \"d\"\n\
         [[regra]]\nid = \"winsxs\"\nonde = \"sistema\"\ncaminho = 'Windows\\WinSxS'\ncategoria = \"sistema\"\nseguranca = \"protegido\"\ntexto = \"WinSxS\"\nesperado = \"5 a 15 GB\"\n\
         [[regra]]\nid = \"vago\"\nonde = \"sistema\"\ncaminho = 'ProgramData\\Lixo'\ncategoria = \"cache\"\nseguranca = \"revisar\"\ntexto = \"x\"\nesperado = \"até alguns GB\"\n",
    )
    .unwrap();
    let m = ida_rules::matches(&idx, &ctx(), &pack);
    assert_eq!(m.len(), 2);
    let a = above_expected(&idx, &m);
    assert_eq!(a.len(), 1, "a faixa vaga não vira alerta");
    assert_eq!((a[0].measured, a[0].reference), (20 * GB, Some(15 * GB)));
    assert_eq!(a[0].source, "regra winsxs");
    // 18 GB contra 15 GB (20% acima): dentro da margem de 25%, sem alerta.
    let menor = maquina_com_winsxs(18 * GB);
    let m = ida_rules::matches(&menor, &ctx(), &pack);
    assert!(above_expected(&menor, &m).is_empty());
}

fn semanas(uso_por_semana: &[u64]) -> Vec<Point> {
    let n = uso_por_semana.len() as u64;
    uso_por_semana
        .iter()
        .enumerate()
        .map(|(i, &u)| Point {
            unix: NOW - (n - 1 - i as u64) * 7 * DAY,
            used: u,
            total: 1000 * GB,
            entries: 0,
        })
        .collect()
}

#[test]
fn fast_growth_against_the_drives_own_pace() {
    // +2 GB por semana, depois +25 GB na última.
    let p = semanas(&[100 * GB, 102 * GB, 104 * GB, 106 * GB, 131 * GB]);
    let a = fast_growth(&p, NOW, "C:").expect("alerta");
    assert_eq!(a.measured, 25 * GB);
    assert_eq!(a.reference, Some(2 * GB));
    assert_eq!(a.days, Some(7));
    // O mesmo +25 GB numa unidade que sempre cresce 20 GB por semana: normal.
    assert!(fast_growth(
        &semanas(&[100 * GB, 120 * GB, 140 * GB, 160 * GB, 185 * GB]),
        NOW,
        "C:"
    )
    .is_none());
    // +8 GB: abaixo do mínimo de 10 GB.
    assert!(fast_growth(
        &semanas(&[100 * GB, 100 * GB, 100 * GB, 100 * GB, 108 * GB]),
        NOW,
        "C:"
    )
    .is_none());
    // Histórico curto (2 semanas): sem referência, sem alerta.
    assert!(fast_growth(&semanas(&[100 * GB, 101 * GB, 140 * GB]), NOW, "C:").is_none());
    // Última medida antiga: não é "a última semana".
    assert!(fast_growth(&p, NOW + 5 * DAY, "C:").is_none());
    assert!(fast_growth(&[], NOW, "C:").is_none());
}

#[test]
fn unowned_program_data_only_when_nothing_recognizes_it() {
    let idx = maquina();
    let conhecido = idx.lookup(["ProgramData", "Conhecido"]).unwrap();
    let cl = ida_classify::classify(
        &idx,
        vec![Claim {
            node: conhecido,
            scope: Scope::Subtree,
            category: Category::Program,
            safety: Safety::DoNotModify,
            owner: Some("Programa".into()),
            evidence: Evidence {
                layer: Layer::Provider,
                confidence: Confidence::High,
                what: "x".into(),
                source: "x".into(),
            },
        }],
    );
    let cats = cl.categories(&idx);
    let mut got: Vec<String> = unowned_program_data(&idx, &cats, &ctx())
        .into_iter()
        .map(|a| a.path)
        .collect();
    got.sort();
    assert_eq!(
        got,
        [
            "C:\\ProgramData\\Lixo",
            "C:\\Users\\ana\\AppData\\Local\\SemDono"
        ]
    );
    // Fora da unidade do Windows, não se aplica.
    let outra = Context {
        system_volume: false,
        ..ctx()
    };
    assert!(unowned_program_data(&idx, &cats, &outra).is_empty());
}

#[test]
fn old_large_files_by_modification_date() {
    let idx = maquina();
    let cl = ida_classify::classify(&idx, Vec::new());
    let cats = cl.categories(&idx);
    let a = old_large_files(&idx, &cats, NOW);
    let nomes: Vec<&str> = a.iter().map(|x| x.label.as_str()).collect();
    assert_eq!(
        nomes,
        ["ferias-2019.mp4"],
        "recente e pequeno ficam de fora"
    );
    assert_eq!(a[0].days, Some(4 * 365));
    // Arquivo de jogo não entra, mesmo antigo.
    let jogo = idx.lookup(["Users", "ana", "Videos"]).unwrap();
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
    assert!(old_large_files(&idx, &cl.categories(&idx), NOW).is_empty());
    let _ = Index::ROOT;
}
