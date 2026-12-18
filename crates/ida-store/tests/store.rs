//! A porta de escrita só grava dentro da pasta de dados (ADR 0010).

use std::path::{Path, PathBuf};

use ida_store::{validate, DataDir, Refusal, StoreError};

struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let n = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Temp(std::env::temp_dir().join(format!("ida-store-{tag}-{}-{n}", std::process::id())))
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn refuses_paths_that_could_leave_the_data_folder() {
    let cases: &[(&str, Refusal)] = &[
        ("", Refusal::Empty),
        ("../fora.bin", Refusal::Traversal),
        ("snapshots/../../fora.bin", Refusal::Traversal),
        ("./a.bin", Refusal::Traversal),
        ("snap.bin:oculto", Refusal::InvalidChar),
        ("CON", Refusal::ReservedName),
        ("nul.txt", Refusal::ReservedName),
        ("com1 .log", Refusal::ReservedName),
        ("termina.", Refusal::TrailingDotOrSpace),
        ("termina ", Refusal::TrailingDotOrSpace),
        ("a*b", Refusal::InvalidChar),
    ];
    for (p, want) in cases {
        assert_eq!(validate(Path::new(p)).unwrap_err(), *want, "{p:?}");
    }
    #[cfg(windows)]
    for p in [r"C:\Windows\x.bin", r"\\?\C:\x.bin", r"\x.bin", r"C:x.bin"] {
        assert_eq!(
            validate(Path::new(p)).unwrap_err(),
            Refusal::NotRelative,
            "{p}"
        );
    }
    assert_eq!(
        validate(Path::new("snapshots/C/2026-12-12.ida")).unwrap(),
        vec!["snapshots", "C", "2026-12-12.ida"]
    );
}

#[test]
fn writes_atomically_and_reads_back() {
    let t = Temp::new("rw");
    let d = DataDir::open(&t.0).unwrap();
    let rel = Path::new("snapshots/C/primeiro.ida");
    d.write(rel, b"versao 1").unwrap();
    d.write(rel, b"versao 2, maior").unwrap();
    assert_eq!(d.read(rel).unwrap(), b"versao 2, maior");
    // Nenhum temporário esquecido.
    let left: Vec<_> = std::fs::read_dir(t.0.join("snapshots/C"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(left.len(), 1, "{left:?}");
    d.remove(rel).unwrap();
    assert!(matches!(d.read(rel), Err(StoreError::Io(_))));
    assert!(matches!(
        d.write(Path::new("../fora.bin"), b"x"),
        Err(StoreError::Refused(Refusal::Traversal))
    ));
    assert!(!t.0.parent().unwrap().join("fora.bin").exists());
}

#[test]
fn relative_root_is_refused() {
    assert!(matches!(
        DataDir::open(Path::new("dados")),
        Err(StoreError::Refused(Refusal::NotRelative))
    ));
}

/// Uma junção dentro da pasta de dados apontando para fora não pode receber escrita.
#[cfg(windows)]
#[test]
fn junction_inside_data_folder_is_refused() {
    let t = Temp::new("junc");
    let fora = Temp::new("alvo");
    std::fs::create_dir_all(&fora.0).unwrap();
    let d = DataDir::open(&t.0).unwrap();
    let st = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(t.0.join("snapshots"))
        .arg(&fora.0)
        .output()
        .unwrap();
    assert!(st.status.success(), "mklink falhou: {st:?}");
    let r = d.write(Path::new("snapshots/x.ida"), b"x");
    assert!(
        matches!(r, Err(StoreError::Refused(Refusal::ReparsePoint))),
        "{r:?}"
    );
    assert!(
        !fora.0.join("x.ida").exists(),
        "a escrita saiu da pasta de dados"
    );
    // Remove só o link (o alvo é apagado pelo próprio Temp).
    std::fs::remove_dir(t.0.join("snapshots")).unwrap();
}

#[test]
fn snapshot_save_list_load() {
    use ida_index::{flags, EntryMeta, IndexBuilder};
    use ida_store::snapshot::{self, SnapshotMeta};
    let t = Temp::new("snap");
    let d = DataDir::open(&t.0).unwrap();
    let mut b = IndexBuilder::new(5, "C:");
    for (k, p, n, dir, size) in [
        (10, 5, "Jogos", true, 0),
        (11, 10, "jogo.pak", false, 123_456),
    ] {
        b.push(
            n,
            EntryMeta {
                key: k,
                parent_key: p,
                flags: if dir { flags::DIR } else { 0 },
                logical: size,
                allocated: size.div_ceil(4096) * 4096,
                ..Default::default()
            },
        );
    }
    let idx = b.finish();
    let mut metas = Vec::new();
    for (i, backend) in ["win-api", "mft"].iter().enumerate() {
        let m = SnapshotMeta {
            root: "C:".into(),
            backend: (*backend).into(),
            filesystem: Some("NTFS".into()),
            created_unix: 1_765_512_000 + i as u64 * 60,
            usn: None,
        };
        snapshot::save(&d, &m, &idx).unwrap();
        metas.push(m);
    }
    let found = snapshot::list(&d, "C:").unwrap();
    assert_eq!(found.len(), 2);
    assert!(found[0]
        .to_string_lossy()
        .contains("20251212-040000-win-api"));
    let (m, back) = snapshot::load(&d, &found[1]).unwrap();
    assert_eq!(m, metas[1]);
    assert_eq!(
        back.totals(ida_index::Index::ROOT),
        idx.totals(ida_index::Index::ROOT)
    );
    assert_eq!(
        back.lookup(["Jogos", "jogo.pak"])
            .map(|n| back.own_size(n).0),
        Some(123_456)
    );

    // Arquivo truncado: erro, não pânico.
    let bytes = std::fs::read(t.0.join(&found[1])).unwrap();
    for cut in [0, 5, 12, 40, bytes.len() / 2, bytes.len() - 1] {
        assert!(snapshot::decode(&bytes[..cut]).is_err(), "corte em {cut}");
    }
    assert!(snapshot::list(&d, "Z:").unwrap().is_empty());

    // Só os mais novos ficam.
    assert_eq!(snapshot::prune(&d, "C:", 1).unwrap(), 1);
    let left = snapshot::list(&d, "C:").unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(
        snapshot::created_from_name(&left[0]),
        Some(metas[1].created_unix)
    );
}

#[test]
fn history_appends_per_volume() {
    use ida_store::history::{self, Point};
    let t = Temp::new("hist");
    let d = DataDir::open(&t.0).unwrap();
    assert!(history::load(&d, "C:").unwrap().is_empty());
    let p = |unix, used| Point {
        unix,
        used,
        total: 1_000,
        entries: 3,
    };
    history::append(&d, "C:", p(20, 600)).unwrap();
    history::append(&d, "C:", p(10, 500)).unwrap();
    history::append(&d, r"D:\", p(15, 100)).unwrap();
    assert_eq!(
        history::load(&d, r"C:\").unwrap(),
        vec![p(10, 500), p(20, 600)]
    );
    assert_eq!(history::load(&d, "D:").unwrap().len(), 1);
    assert!(t.0.join("historico").join("C.csv").is_file());
    assert!(
        history::append(&d, "C:", p(30, 2_000)).is_err(),
        "usado > total"
    );
    assert_eq!(history::load(&d, "C:").unwrap().len(), 2);
}

#[test]
fn notes_are_set_replaced_and_removed() {
    use ida_store::notes::{self, Note};
    let t = Temp::new("notas");
    let d = DataDir::open(&t.0).unwrap();
    let n = |path: &str, ignored, text: &str| Note {
        path: path.into(),
        ignored,
        text: text.into(),
        game: None,
    };
    notes::set(&d, "C:", n(r"Jogos\Antigo", true, "")).unwrap();
    notes::set(&d, "C:", n("Fotos", false, "não\tmexer")).unwrap();
    notes::set(&d, "C:", n(r"jogos\antigo", true, "save salvo")).unwrap();
    assert_eq!(
        notes::load(&d, "C:").unwrap(),
        vec![
            n("Fotos", false, "não mexer"),
            n(r"jogos\antigo", true, "save salvo")
        ]
    );
    notes::set(&d, "C:", n("FOTOS", false, "")).unwrap();
    assert_eq!(notes::load(&d, "C:").unwrap().len(), 1);
    assert!(notes::set(&d, "C:", n(r"..\fora", true, "")).is_err());
    assert!(notes::load(&d, "D:").unwrap().is_empty());
}
