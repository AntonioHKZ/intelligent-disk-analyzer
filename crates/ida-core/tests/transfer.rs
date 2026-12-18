//! Planejador de transferências (Fase 6, etapa 1): onde um item caberia e o
//! caminho oficial do launcher.

use ida_core::drives::Drive;
use ida_core::transfer::{destinations, flow, Flow};
use ida_identify::games::Launcher;
use ida_scan::storage::MediaKind;

const GB: u64 = 1_000_000_000;

fn d(letter: char, fs: &str, free: u64, media: MediaKind, removable: bool) -> Drive {
    Drive {
        letter,
        label: String::new(),
        filesystem: fs.into(),
        total: 2000 * GB,
        free,
        media,
        removable,
    }
}

#[test]
fn destinations_need_margin_ntfs_and_a_fixed_drive() {
    let drives = [
        d('C', "NTFS", 20 * GB, MediaKind::Ssd, false),
        d('D', "NTFS", 500 * GB, MediaKind::Hdd, false),
        d('E', "exFAT", 1000 * GB, MediaKind::Ssd, false),
        d('F', "NTFS", 900 * GB, MediaKind::Ssd, true),
        d('G', "NTFS", 105 * GB, MediaKind::Ssd, false), // cabe sem folga, não com ela
        d('H', "NTFS", 300 * GB, MediaKind::Ssd, false),
    ];
    let r = destinations(100 * GB, 'c', MediaKind::Ssd, &drives);
    let letras: Vec<char> = r.iter().map(|x| x.letter).collect();
    // As que servem primeiro (SSD antes de HD), a de origem nunca aparece.
    assert_eq!(&letras[..2], ['H', 'D']);
    assert!(!letras.contains(&'C'));
    let de = |l: char| r.iter().find(|x| x.letter == l).unwrap();
    assert!(de('H').fits && de('H').note.is_none());
    assert!(de('D').fits && de('D').note.as_deref().unwrap().contains("devagar"));
    assert!(!de('E').fits && de('E').note.as_deref().unwrap().contains("exFAT"));
    assert!(!de('F').fits && de('F').note.as_deref().unwrap().contains("removível"));
    assert!(!de('G').fits && de('G').note.as_deref().unwrap().contains("folga"));
}

#[test]
fn every_launcher_has_a_flow_in_words() {
    for l in [
        Launcher::Steam,
        Launcher::Epic,
        Launcher::Gog,
        Launcher::Xbox,
        Launcher::Ea,
        Launcher::Ubisoft,
        Launcher::BattleNet,
        Launcher::Riot,
        Launcher::Amazon,
        Launcher::Itch,
    ] {
        let (_, passos) = flow(l);
        assert!(!passos.is_empty(), "{l:?}");
    }
    assert_eq!(flow(Launcher::Steam).0, Flow::Official);
    assert_eq!(flow(Launcher::Riot).0, Flow::Reinstall);
    assert_eq!(flow(Launcher::Gog).0, Flow::Locate);
}

#[cfg(windows)]
#[test]
fn windows_known_folders_come_with_real_paths() {
    let p = ida_core::transfer::known_folders();
    assert!(p.len() >= 5, "{p:?}");
    for (nome, caminho) in &p {
        let b = caminho.as_bytes();
        assert!(
            b.len() > 3 && b[1] == b':' && b[2] == b'\\',
            "{nome}: {caminho}"
        );
    }
    assert!(p.iter().any(|(n, _)| *n == "Downloads"));
}
