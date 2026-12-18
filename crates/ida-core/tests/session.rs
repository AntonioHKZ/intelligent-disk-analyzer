//! Sessão de análise de ponta a ponta (cria pastas temporárias: só em tests/, ADR 0003).

use std::path::{Path, PathBuf};

use ida_core::session::{Phase, Session, StartError};
use ida_index::Index;

fn temp_tree(tag: &str, files: usize) -> PathBuf {
    let d = std::env::temp_dir().join(format!("ida-core-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    for i in 0..files {
        let p = d.join(format!("p{}", i % 7));
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join(format!("f{i}.bin")), vec![0u8; 100 + i]).unwrap();
    }
    d
}

#[test]
fn scan_completes_and_exposes_the_index() {
    let d = temp_tree("ok", 50);
    let mut s = Session::new();
    assert_eq!(s.progress().phase, Phase::Idle);
    s.start_folder(&d).unwrap();
    s.wait();
    let p = s.progress();
    assert_eq!(p.phase, Phase::Done, "{p:?}");
    assert!(p.entries >= 57);
    let files = s.with_index(|i| i.totals(Index::ROOT).files).unwrap();
    assert_eq!(files, 50);
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn unknown_drive_and_busy_are_refused() {
    let mut s = Session::new();
    assert_eq!(s.start('1'), Err(StartError::UnknownDrive));
    let d = temp_tree("busy", 3_000);
    s.start_folder(&d).unwrap();
    // Uma segunda análise durante a primeira é recusada (se a primeira ainda roda).
    if s.progress().phase == Phase::Scanning {
        assert_eq!(s.start_folder(&d), Err(StartError::Busy));
    }
    s.cancel();
    s.wait();
    assert!(matches!(s.progress().phase, Phase::Cancelled | Phase::Done));
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn network_relative_and_missing_paths_are_refused() {
    let mut s = Session::new();
    for p in [r"\\servidor\pasta", "relativa", r"C:\nao-existe-ida-xyz"] {
        assert_eq!(
            s.start_folder(Path::new(p)),
            Err(StartError::UnknownDrive),
            "{p}"
        );
    }
}

#[test]
fn opening_a_snapshot_is_instant_and_marked() {
    use ida_core::session::{Phase, Session};
    use ida_index::{flags, EntryMeta, IndexBuilder};
    let mut b = IndexBuilder::new(0, "X:");
    b.push(
        "pasta",
        EntryMeta {
            key: 1,
            parent_key: 0,
            flags: flags::DIR,
            ..Default::default()
        },
    );
    b.push(
        "a.bin",
        EntryMeta {
            key: 2,
            parent_key: 1,
            logical: 4096,
            allocated: 4096,
            ..Default::default()
        },
    );
    let mut s = Session::new();
    s.open_snapshot(std::env::temp_dir(), b.finish(), 1_765_512_000)
        .unwrap();
    s.wait();
    let p = s.progress();
    assert_eq!(p.phase, Phase::Done);
    assert_eq!(p.saved_at, Some(1_765_512_000));
    assert_eq!(p.entries, 3);
    assert_eq!(s.method(), "snapshot");
    assert_eq!(s.with_index(|i| i.len()), Some(3));
}
