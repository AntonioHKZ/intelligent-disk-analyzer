//! Testes do backend portátil sobre árvores temporárias.
//! (Testes podem criar arquivos; o código de `src/` não pode.)

use std::fs;
use std::path::{Path, PathBuf};

#[cfg_attr(not(unix), allow(unused_imports))]
use ida_index::{flags, Index};
use ida_scan::{scan, Backend, ScanControl, ScanOptions};

struct TempTree(PathBuf);

impl TempTree {
    fn new(tag: &str) -> Self {
        let p =
            std::env::temp_dir().join(format!("ida-test-{tag}-{}-{}", std::process::id(), nanos()));
        fs::create_dir_all(&p).unwrap();
        TempTree(p)
    }
    fn file(&self, rel: &str, size: usize) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![7u8; size]).unwrap();
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn nanos() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos()
}

fn run(root: &Path, threads: usize) -> Index {
    let out = scan(
        root,
        Backend::Portable,
        &ScanOptions {
            threads,
            ..Default::default()
        },
        &ScanControl::default(),
    )
    .unwrap();
    assert!(!out.cancelled);
    out.index
}

#[test]
fn sizes_and_structure() {
    let t = TempTree::new("sizes");
    t.file("Jogos/Hades/game.pak", 300_000);
    t.file("Jogos/Hades/Content/a.bin", 20_000);
    t.file("Downloads/setup.exe", 50_000);
    t.file("vazio.txt", 0);
    let idx = run(&t.0, 4);
    let tot = idx.totals(Index::ROOT);
    assert_eq!(tot.logical, 370_000);
    assert_eq!(tot.files, 4);
    let hades = idx.lookup(["Jogos", "Hades"]).unwrap();
    assert_eq!(idx.totals(hades).logical, 320_000);
    assert!(idx.is_dir(hades));
    // O alocado nunca é menor que o lógico para arquivos densos.
    assert!(idx.totals(hades).allocated >= 320_000);
    assert_eq!(idx.name(idx.largest_files(1)[0]), "game.pak");
}

#[test]
fn same_result_with_any_thread_count() {
    let t = TempTree::new("threads");
    for i in 0..40 {
        t.file(&format!("d{}/e{}/f{i}.bin", i % 7, i % 3), 1000 + i * 37);
    }
    let a = run(&t.0, 1);
    let b = run(&t.0, 8);
    assert_eq!(a.totals(Index::ROOT), b.totals(Index::ROOT));
    assert_eq!(a.len(), b.len());
}

#[cfg(unix)]
#[test]
fn links_are_not_followed_and_hard_links_count_once() {
    use std::os::unix::fs::symlink;
    let t = TempTree::new("links");
    t.file("dados/grande.bin", 100_000);
    let outside = TempTree::new("outside");
    outside.file("segredo.bin", 999_999);
    // Laço de volta à raiz e link para fora da árvore: nenhum pode ser seguido.
    symlink(&t.0, t.0.join("dados/laco")).unwrap();
    symlink(&outside.0, t.0.join("fora")).unwrap();
    fs::hard_link(t.0.join("dados/grande.bin"), t.0.join("copia-hardlink.bin")).unwrap();

    let idx = run(&t.0, 4);
    let tot = idx.totals(Index::ROOT);
    assert_eq!(
        tot.files,
        1 + 2,
        "grande.bin + 2 links simbólicos (o hard link não conta)"
    );
    assert!(
        tot.logical < 200_000,
        "o hard link e o link externo não podem somar: {}",
        tot.logical
    );
    let laco = idx.lookup(["dados", "laco"]).unwrap();
    assert!(idx.flags(laco) & flags::REPARSE != 0);
    assert_eq!(idx.children(laco).count(), 0);
    assert_eq!(idx.stats().hardlink_dups, 1);
}

#[cfg(unix)]
#[test]
fn unreadable_folder_is_flagged_not_zero() {
    use std::os::unix::fs::PermissionsExt;
    let t = TempTree::new("denied");
    t.file("fechada/x.bin", 10);
    let p = t.0.join("fechada");
    fs::set_permissions(&p, fs::Permissions::from_mode(0o000)).unwrap();
    let readable = fs::read_dir(&p).is_ok(); // root ignora permissões
    let out = scan(
        &t.0,
        Backend::Portable,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap();
    fs::set_permissions(&p, fs::Permissions::from_mode(0o755)).unwrap();
    if readable {
        eprintln!("executando como root: teste de permissão não se aplica");
        return;
    }
    let id = out.index.lookup(["fechada"]).unwrap();
    assert!(out.index.flags(id) & flags::ACCESS_DENIED != 0);
    assert_eq!(out.counters.access_denied, 1);
}

#[test]
fn cancel_stops_early() {
    let t = TempTree::new("cancel");
    t.file("a/b.bin", 10);
    let ctl = ScanControl::default();
    ctl.cancel();
    let out = scan(&t.0, Backend::Portable, &ScanOptions::default(), &ctl).unwrap();
    assert!(out.cancelled);
}

#[test]
fn windows_backends_report_unsupported_elsewhere() {
    if cfg!(windows) {
        return;
    }
    let r = scan(
        Path::new("/"),
        Backend::Mft,
        &ScanOptions::default(),
        &ScanControl::default(),
    );
    assert!(r.is_err());
}
