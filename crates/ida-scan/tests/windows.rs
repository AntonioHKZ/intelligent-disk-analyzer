//! Testes dos backends do Windows. Rodam no CI (windows-latest).
//! O teste da MFT exige administrador e a variável IDA_MFT_TEST=1.
#![cfg(windows)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use ida_index::{flags, Index};
use ida_scan::{scan, Backend, ScanControl, ScanOptions};

struct TempTree(PathBuf);

impl TempTree {
    fn new(tag: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let p = std::env::temp_dir().join(format!("ida-win-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(&p).unwrap();
        // Caminho longo e real (sem nomes 8.3 como RUNNER~1), como aparece na MFT.
        TempTree(fs::canonicalize(&p).unwrap())
    }
    fn file(&self, rel: &str, size: usize) {
        let p = self.0.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![7u8; size]).unwrap();
    }
    fn plain(&self) -> PathBuf {
        let s = self.0.to_string_lossy();
        PathBuf::from(s.strip_prefix(r"\\?\").unwrap_or(&s).to_string())
    }
}

impl Drop for TempTree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Cenário: 3 arquivos, um hard link, uma junção em laço e um nome com acento.
fn build_scenario(t: &TempTree) {
    t.file("jogos/Hades/game.pak", 300_000);
    t.file("jogos/Hades/Content/a.bin", 20_000);
    t.file("Relatório de ação.txt", 1_234);
    fs::hard_link(t.0.join("jogos/Hades/game.pak"), t.0.join("hardlink.pak")).unwrap();
    let st = Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(t.plain().join("jogos").join("laco"))
        .arg(t.plain())
        .output()
        .unwrap();
    assert!(st.status.success(), "mklink falhou: {st:?}");
}

fn check_subtree(idx: &Index, root: ida_index::NodeId) {
    let tot = idx.totals(root);
    assert_eq!(
        tot.logical, 321_234,
        "o hard link não pode somar duas vezes"
    );
    assert_eq!(tot.files, 3);
    let hades = idx
        .children(root)
        .find(|&c| idx.name(c) == "jogos")
        .unwrap();
    let laco = idx
        .children(hades)
        .find(|&c| idx.name(c) == "laco")
        .unwrap();
    assert!(idx.flags(laco) & flags::REPARSE != 0);
    assert_eq!(
        idx.children(laco).count(),
        0,
        "a junção não pode ser seguida"
    );
    assert!(idx
        .children(root)
        .any(|c| idx.name(c) == "Relatório de ação.txt"));
    // Alocado real (não apenas o lógico, como no backend portátil).
    assert!(tot.allocated >= 4096 * 3);
}

#[test]
fn win_api_backend_matches_expected() {
    let t = TempTree::new("api");
    build_scenario(&t);
    let out = scan(
        &t.plain(),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap();
    assert_eq!(out.filesystem.as_deref(), Some("NTFS"));
    check_subtree(&out.index, Index::ROOT);
    assert_eq!(out.index.stats().hardlink_dups, 1);
}

#[test]
fn win_api_and_portable_agree_on_logical_size() {
    let t = TempTree::new("agree");
    for i in 0..60 {
        t.file(&format!("d{}/e{}/f{i}.bin", i % 7, i % 3), 1000 + i * 37);
    }
    let a = scan(
        &t.plain(),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap();
    let b = scan(
        &t.plain(),
        Backend::Portable,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap();
    assert_eq!(
        a.index.totals(Index::ROOT).logical,
        b.index.totals(Index::ROOT).logical
    );
    assert_eq!(a.index.len(), b.index.len());
}

#[test]
fn win_api_handles_long_paths() {
    let t = TempTree::new("long");
    let mut rel = String::new();
    for i in 0..12 {
        rel.push_str(&format!("pasta-com-nome-bem-comprido-{i:02}/"));
    }
    rel.push_str("fundo.bin");
    t.file(&rel, 777);
    let out = scan(
        &t.plain(),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap();
    assert_eq!(out.index.totals(Index::ROOT).logical, 777);
}

/// Lê a MFT do volume do diretório temporário e procura o cenário dentro dela.
#[test]
fn mft_backend_finds_scenario() {
    if std::env::var("IDA_MFT_TEST").as_deref() != Ok("1") {
        eprintln!("IDA_MFT_TEST != 1: teste da MFT ignorado");
        return;
    }
    let t = TempTree::new("mft");
    build_scenario(&t);
    let plain = t.plain();
    let letter = &plain.to_string_lossy()[..1];
    let vol = PathBuf::from(format!("{letter}:\\"));
    // Grava o cache do volume para que a MFT lida do disco já contenha o cenário.
    let flushed = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("Write-VolumeCache {letter}"),
        ])
        .status()
        .unwrap();
    assert!(flushed.success());
    let out = scan(
        &vol,
        Backend::Mft,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap();
    let rel = plain.strip_prefix(&vol).unwrap();
    let parts: Vec<String> = rel
        .iter()
        .map(|c| c.to_string_lossy().into_owned())
        .collect();
    let node = out
        .index
        .lookup(parts.iter().map(String::as_str))
        .unwrap_or_else(|| panic!("cenário não encontrado na MFT: {}", rel.display()));
    check_subtree(&out.index, node);
    assert_eq!(out.counters.corrupt_records, 0);
    // Metadados do NTFS aparecem na raiz.
    let mft = out
        .index
        .find_child(Index::ROOT, "$MFT")
        .expect("$MFT na raiz");
    assert!(out.index.flags(mft) & flags::FS_METADATA != 0);
    assert!(out.index.own_size(mft).1 > 0);
}

#[test]
fn mft_backend_rejects_non_root_paths() {
    let r = scan(
        Path::new(r"C:\Windows"),
        Backend::Mft,
        &ScanOptions::default(),
        &ScanControl::default(),
    );
    assert!(r.is_err());
}

/// Pasta com UTF-16 inválido no nome (surrogate solto, permitido no NTFS):
/// o nome exato é preservado e a pasta é lida pelo nome real, não pelo de exibição.
#[test]
fn invalid_utf16_names_are_kept_exact_and_descended() {
    use std::os::windows::ffi::OsStringExt;
    let t = TempTree::new("wtf");
    let bad: Vec<u16> = vec![0x6A, 0xD800, 0x6B]; // "j", surrogate solto, "k"
    let dir = t.0.join(std::ffi::OsString::from_wide(&bad));
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join("dentro.bin"), vec![1u8; 4321]).unwrap();
    for b in [Backend::WinApi, Backend::Portable] {
        let out = scan(
            &t.plain(),
            b,
            &ScanOptions::default(),
            &ScanControl::default(),
        )
        .unwrap();
        let idx = &out.index;
        let d = idx
            .children(Index::ROOT)
            .find(|&c| idx.flags(c) & flags::NAME_LOSSY != 0)
            .unwrap_or_else(|| panic!("{}: pasta com nome inválido não marcada", b.name()));
        assert_eq!(idx.exact_name(d), Some(&bad[..]), "{}", b.name());
        assert_eq!(
            idx.totals(d).logical,
            4321,
            "{}: a pasta não foi lida",
            b.name()
        );
        assert_eq!(out.counters.other_errors, 0, "{}", b.name());
        let f = idx.find_child(d, "dentro.bin").unwrap();
        let path = idx.path_wide(f, u16::from(b'\\'));
        let root: Vec<u16> =
            std::os::windows::ffi::OsStrExt::encode_wide(t.plain().as_os_str()).collect();
        assert!(path.starts_with(&root[..root.len() - 1]), "{}", b.name());
        assert!(path.windows(3).any(|w| w == &bad[..]), "{}", b.name());
    }
}

/// Consultas de espaço sem administrador, no volume do diretório temporário.
#[test]
fn volume_space_and_ntfs_info_without_admin() {
    let t = TempTree::new("space");
    let (total, free) = ida_scan::space::volume_space(&t.plain()).expect("espaço do volume");
    assert!(total > 0 && free <= total);
    let n = ida_scan::space::ntfs_info(&t.plain()).expect("metadados do NTFS sem administrador");
    assert!(n.mft_bytes >= 16 * 1024, "MFT de {} bytes", n.mft_bytes);
    assert!(n.bitmap_bytes > 0);
    // Uma pasta que não é a raiz do volume não tem relatório de espaço.
    t.file("x.bin", 10);
    let out = scan(
        &t.plain(),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap();
    assert!(ida_scan::space::explain(&t.plain(), &out).is_none());
}

/// Tipo de mídia sem administrador; no CI o driver pode não informar.
#[test]
fn media_kind_is_reported_without_admin() {
    let t = TempTree::new("media");
    let m = ida_scan::storage::media_kind(&t.plain());
    eprintln!("mídia do diretório temporário: {}", m.name());
    let out = scan(
        &t.plain(),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap();
    assert_eq!(out.media, m);
}

/// O modo de segundo plano é desfeito ao sair do escopo: se a thread
/// continuasse em segundo plano, entrar de novo falharia.
#[test]
fn background_io_is_restored_on_drop() {
    use ida_scan::storage::BackgroundIo;
    {
        let g = BackgroundIo::enter(true);
        assert!(g.is_active(), "não entrou em segundo plano");
        assert!(
            !BackgroundIo::enter(true).is_active(),
            "o Windows aceita entrar duas vezes?"
        );
    }
    assert!(
        BackgroundIo::enter(true).is_active(),
        "a thread ficou em segundo plano"
    );
    assert!(!BackgroundIo::enter(false).is_active());
}

/// Diário de alterações: posição sem administrador; leitura com administrador (CI).
#[test]
fn usn_journal_reports_create_rename_and_delete() {
    use ida_scan::usn::{journal_position, read_changes, UsnError};
    let t = TempTree::new("usn");
    let Some(before) = journal_position(&t.plain()) else {
        eprintln!("volume sem diário ativo: teste ignorado");
        return;
    };
    assert!(before.next_usn >= before.first_usn);
    let tag = format!("{}-{}", std::process::id(), before.next_usn);
    let a = t.0.join(format!("usn-novo-{tag}.bin"));
    fs::write(&a, vec![1u8; 10_000]).unwrap();
    let renamed = t.0.join(format!("usn-renomeado-{tag}.bin"));
    fs::rename(&a, &renamed).unwrap();
    let gone = t.0.join(format!("usn-apagado-{tag}.bin"));
    fs::write(&gone, b"x").unwrap();
    fs::remove_file(&gone).unwrap();

    let letter = t.plain().to_string_lossy().chars().next().unwrap();
    let elevated = std::process::Command::new("net")
        .arg("session")
        .output()
        .is_ok_and(|o| o.status.success());
    match read_changes(letter, before) {
        Ok((after, changes)) => {
            assert!(elevated, "o diário só deveria ser lido com administrador");
            assert!(after.next_usn > before.next_usn);
            let r = changes
                .iter()
                .find(|c| c.name == format!("usn-renomeado-{tag}.bin"))
                .expect("renomeação registrada");
            assert!(
                r.created && r.renamed && r.data_changed && !r.deleted,
                "{r:?}"
            );
            let d = changes
                .iter()
                .find(|c| c.name == format!("usn-apagado-{tag}.bin"))
                .expect("exclusão registrada");
            assert!(d.created && d.deleted, "{d:?}");
        }
        Err(UsnError::NeedsElevation) => assert!(!elevated),
        Err(e) => panic!("erro inesperado: {e}"),
    }
}
