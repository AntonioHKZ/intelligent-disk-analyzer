//! "O que mudou desde a última análise" (Fase 4, etapa 1).

use ida_core::diff::{diff, Kind};
use ida_index::{flags, EntryMeta, Index, IndexBuilder};

/// (chave, chave da mãe, nome, pasta?, bytes)
fn build(entries: &[(u64, u64, &str, bool, u64)]) -> Index {
    let mut b = IndexBuilder::new(0, "C:");
    for &(key, parent, name, dir, size) in entries {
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

fn antes() -> Index {
    build(&[
        (1, 0, "Users", true, 0),
        (2, 1, "ana", true, 0),
        (3, 2, "AppData", true, 0),
        (4, 3, "cache", true, 0),
        (5, 4, "c1", false, 1000),
        (6, 2, "Videos", true, 0),
        (7, 6, "v.mp4", false, 5000),
        (8, 0, "Jogos", true, 0),
        (9, 8, "A", true, 0),
        (10, 9, "a.pak", false, 10_000),
        (11, 0, "Velho", true, 0),
        (12, 11, "x", false, 3000),
        (13, 0, "Docs", true, 0),
        (14, 13, "d.txt", false, 100),
        (15, 0, "Logs", true, 0),
        (16, 15, "l0", false, 200),
    ])
}

fn depois() -> Index {
    let mut e = vec![
        // "users" em minúsculas: o NTFS não diferencia.
        (1, 0, "users", true, 0),
        (2, 1, "ana", true, 0),
        (3, 2, "AppData", true, 0),
        (4, 3, "cache", true, 0),
        (5, 4, "c1", false, 1000),
        (17, 4, "c2", false, 4000),
        (6, 2, "Videos", true, 0),
        (7, 6, "v.mp4", false, 5000),
        (8, 0, "Jogos", true, 0),
        (9, 8, "A", true, 0),
        (10, 9, "a.pak", false, 30_000),
        (18, 0, "Novo", true, 0),
        (19, 18, "n.bin", false, 7000),
        (13, 0, "Docs", true, 0),
        (14, 13, "d.txt", false, 150),
        (15, 0, "Logs", true, 0),
        (16, 15, "l0", false, 200),
    ];
    // Muitos arquivos pequenos: nenhum aparece sozinho, a pasta aparece.
    for i in 0..10u64 {
        e.push((
            100 + i,
            15,
            ["l1", "l2", "l3", "l4", "l5", "l6", "l7", "l8", "l9", "la"][i as usize],
            false,
            200,
        ));
    }
    build(&e)
}

#[test]
fn shows_the_most_specific_change_with_numbers() {
    let (a, b) = (antes(), depois());
    let d = diff(&a, &b, 1000, 50);
    assert_eq!(
        d.after_total as i64 - d.before_total as i64,
        20_000 + 7000 + 4000 - 3000 + 50 + 2000
    );
    let got: Vec<(Kind, &str, i64)> = d
        .changes
        .iter()
        .map(|c| (c.kind, c.path.as_str(), c.delta()))
        .collect();
    assert_eq!(
        got,
        [
            (Kind::Grew, "C:\\Jogos\\A\\a.pak", 20_000),
            (Kind::New, "C:\\Novo", 7000),
            (Kind::New, "C:\\users\\ana\\AppData\\cache\\c2", 4000),
            (Kind::Gone, "C:\\Velho", -3000),
            (Kind::Grew, "C:\\Logs", 2000),
        ]
    );
    // Os nós apontam para o índice novo; os removidos não têm nó.
    assert!(d
        .changes
        .iter()
        .all(|c| (c.kind == Kind::Gone) == c.node.is_none()));
    // Videos não mudou: nem foi visitada.
    assert_eq!(
        d.visited, 9,
        "raiz, users, ana, AppData, cache, Jogos, A, Docs, Logs"
    );
}

#[test]
fn identical_indexes_cost_nothing_and_limits_hold() {
    let a = antes();
    let d = diff(&a, &antes(), 1, 50);
    assert!(d.changes.is_empty());
    assert_eq!(d.visited, 0);
    assert_eq!(diff(&antes(), &depois(), 1000, 2).changes.len(), 2);
    let vazio = IndexBuilder::new(0, "C:").finish();
    assert!(diff(&vazio, &depois(), 1, 50).changes.len() <= 50);
}

#[test]
fn shrinking_folder_with_many_small_deletions() {
    let a = depois();
    let b = antes();
    let d = diff(&a, &b, 1000, 50);
    assert!(d
        .changes
        .iter()
        .any(|c| c.kind == Kind::Shrank && c.path == "C:\\Logs" && c.delta() == -2000));
    assert!(d
        .changes
        .iter()
        .any(|c| c.kind == Kind::New && c.path == "C:\\Velho"));
}

/// Snapshot real (`IDA_SNAPSHOT`, só leitura) contra uma análise nova da mesma
/// unidade: `cargo test --release -p ida-core --test diff real -- --ignored --nocapture`.
#[test]
#[ignore = "medição nesta máquina"]
fn real_snapshot_against_a_new_scan() {
    let Some(caminho) = std::env::var_os("IDA_SNAPSHOT") else {
        return;
    };
    let t = std::time::Instant::now();
    let bytes = std::fs::read(&caminho).expect("snapshot");
    let (meta, velho) = ida_store::snapshot::decode(&bytes).expect("snapshot válido");
    let ler = t.elapsed();
    let raiz = format!("{}\\", meta.root.trim_end_matches('\\'));
    let o = ida_scan::scan(
        std::path::Path::new(&raiz),
        ida_scan::Backend::WinApi,
        &ida_scan::ScanOptions::default(),
        &ida_scan::ScanControl::default(),
    )
    .expect("análise");
    let t = std::time::Instant::now();
    let d = diff(&velho, &o.index, 50 * 1024 * 1024, 30);
    let comparar = t.elapsed();
    println!(
        "snapshot lido em {:.2} s; comparação em {:.0} ms; {} pastas visitadas de {}; {} mudanças; {:+.2} GB no total",
        ler.as_secs_f64(),
        comparar.as_secs_f64() * 1e3,
        d.visited,
        o.index.len(),
        d.changes.len(),
        (d.after_total as f64 - d.before_total as f64) / 1e9
    );
    let mut por_tipo = std::collections::BTreeMap::<String, (usize, i64)>::new();
    for c in &d.changes {
        let e = por_tipo.entry(format!("{:?}", c.kind)).or_default();
        e.0 += 1;
        e.1 += c.delta();
    }
    for (k, (n, b)) in por_tipo {
        println!("  {k:<7} {n:>3}  {:+.2} GB", b as f64 / 1e9);
    }
    if std::env::var_os("IDA_MOSTRAR_NOMES").is_some() {
        for c in &d.changes {
            println!(
                "    {:?} {:+.2} GB {}",
                c.kind,
                c.delta() as f64 / 1e9,
                c.path
            );
        }
    }
    assert!(comparar < std::time::Duration::from_secs(1));
}

/// O mesmo arquivo em WinSxS e System32 (hard link): o índice conta no primeiro
/// nome que encontra, e a ordem muda entre análises. Não é mudança.
#[test]
fn hard_link_attribution_flip_is_not_a_change() {
    let build_links = |primeiro_winsxs: bool| {
        let mut b = IndexBuilder::new(0, "C:");
        let dir = |b: &mut IndexBuilder, key, parent, name: &str| {
            b.push(
                name,
                EntryMeta {
                    key,
                    parent_key: parent,
                    flags: flags::DIR,
                    ..Default::default()
                },
            );
        };
        dir(&mut b, 1, 0, "Windows");
        dir(&mut b, 2, 1, "WinSxS");
        dir(&mut b, 3, 1, "System32");
        let arquivo = |b: &mut IndexBuilder, key, parent| {
            b.push(
                "x.dll",
                EntryMeta {
                    key,
                    parent_key: parent,
                    logical: 900 << 20,
                    allocated: 900 << 20,
                    file_id: Some(77),
                    ..Default::default()
                },
            );
        };
        if primeiro_winsxs {
            arquivo(&mut b, 10, 2);
            arquivo(&mut b, 11, 3);
        } else {
            arquivo(&mut b, 11, 3);
            arquivo(&mut b, 10, 2);
        }
        b.finish()
    };
    let (a, b) = (build_links(true), build_links(false));
    // O índice de fato troca de pasta...
    let winsxs = |i: &Index| i.totals(i.lookup(["Windows", "WinSxS"]).unwrap()).allocated;
    assert_ne!(winsxs(&a), winsxs(&b));
    // ...mas a comparação não vê mudança.
    let d = diff(&a, &b, 1, 50);
    assert!(d.changes.is_empty(), "{:?}", d.changes);
    assert_eq!(d.before_total, d.after_total);
}
