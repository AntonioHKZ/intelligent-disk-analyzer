//! Cópia verificada (Fase 6, ADR 0016) com arquivos de verdade: origem na
//! pasta temporária e destino em outra unidade (`IDA_TESTE_COPIA_DESTINO`, ou
//! `D:\` no CI). A origem nunca é tocada; o que falha é desfeito no destino.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use ida_exec::{copy_verified, identity, CopyProgress, Skip};

/// Pasta de destino só deste teste, em outra unidade. No CI ela fica logo
/// abaixo da raiz de D: e não existe ainda (a cópia cria a pasta-mãe e, se
/// falhar, apaga). Fora do CI, uma subpasta de `IDA_TESTE_COPIA_DESTINO`.
fn destino_base(teste: &str) -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("IDA_TESTE_COPIA_DESTINO") {
        let b = PathBuf::from(d).join(teste);
        let _ = std::fs::remove_dir_all(&b);
        std::fs::create_dir_all(&b).unwrap();
        return Some(b);
    }
    if std::env::var_os("CI").is_some() && Path::new("D:\\").exists() {
        let b = PathBuf::from(format!(
            r"D:\ida-teste-copia-{teste}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&b);
        return Some(b);
    }
    eprintln!("pulado: defina IDA_TESTE_COPIA_DESTINO (uma pasta em outra unidade)");
    None
}

fn origem(nome: &str) -> PathBuf {
    let t = std::env::temp_dir();
    let t = std::fs::canonicalize(&t).unwrap_or(t);
    let s = t.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
    let b = Path::new(&s).join(format!("ida-teste-copia-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&b);
    std::fs::create_dir_all(b.join("sub").join("fundo")).unwrap();
    std::fs::write(b.join("jogo.exe"), vec![1u8; 3 * 1024 * 1024 + 17]).unwrap();
    std::fs::write(
        b.join("sub").join("dados.pak"),
        (0..200_000u32).map(|i| i as u8).collect::<Vec<_>>(),
    )
    .unwrap();
    std::fs::write(b.join("sub").join("fundo").join("vazio.txt"), b"").unwrap();
    b
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn total() -> u64 {
    3 * 1024 * 1024 + 17 + 200_000
}

#[test]
fn copies_and_verifies_without_touching_the_source() {
    let Some(base) = destino_base("ok") else {
        return;
    };
    let src = origem("ok");
    let dest = base.join("jogo-ok");
    let e = identity(&s(&src), total()).unwrap();
    let p = CopyProgress::default();
    let r = copy_verified(&s(&src), &s(&dest), &e, &AtomicBool::new(false), &p).unwrap();
    assert_eq!((r.files, r.bytes), (3, total()));
    assert_eq!(p.done.load(std::sync::atomic::Ordering::Relaxed), total());
    for f in ["jogo.exe", r"sub\dados.pak", r"sub\fundo\vazio.txt"] {
        assert_eq!(
            std::fs::read(src.join(f)).unwrap(),
            std::fs::read(dest.join(f)).unwrap(),
            "{f}"
        );
    }
    assert!(
        src.join("jogo.exe").exists(),
        "a origem fica até o executor mandá-la para a Lixeira"
    );
    std::fs::remove_dir_all(&base).ok();
    std::fs::remove_dir_all(&src).ok();
}

#[test]
fn refusals_leave_nothing_behind() {
    let Some(base) = destino_base("recusas") else {
        return;
    };
    let src = origem("recusas");
    let e = identity(&s(&src), total()).unwrap();
    let nao = AtomicBool::new(false);
    let p = CopyProgress::default();

    // Cancelado: o destino some (no CI, também a pasta-mãe que a cópia criou).
    let alvo = base.join("cancelado");
    let r = copy_verified(&s(&src), &s(&alvo), &e, &AtomicBool::new(true), &p);
    assert!(matches!(r, Err(Skip::Failed(_))), "{r:?}");
    assert!(!alvo.exists());
    if std::env::var_os("IDA_TESTE_COPIA_DESTINO").is_none() {
        assert!(!base.exists(), "a pasta-mãe criada pela cópia também sai");
    }

    // Destino que já existe: nada é tocado nele.
    std::fs::create_dir_all(&base).unwrap();
    let existe = base.join("ja-existe");
    std::fs::create_dir_all(&existe).unwrap();
    std::fs::write(existe.join("meu.txt"), b"meu").unwrap();
    assert!(matches!(
        copy_verified(&s(&src), &s(&existe), &e, &nao, &p),
        Err(Skip::Refused(_))
    ));
    assert_eq!(std::fs::read(existe.join("meu.txt")).unwrap(), b"meu");

    // Mesma unidade: recusado sem tocar em nada.
    let mesma = src.parent().unwrap().join("outra-copia");
    assert!(matches!(
        copy_verified(&s(&src), &s(&mesma), &e, &nao, &p),
        Err(Skip::Refused(_))
    ));
    assert!(!mesma.exists());

    // Origem trocada por outra pasta com o mesmo nome.
    std::fs::remove_dir_all(&src).unwrap();
    let _ = origem("recusas");
    let r = copy_verified(&s(&src), &s(&base.join("trocada")), &e, &nao, &p);
    assert!(matches!(r, Err(Skip::Changed(_))), "{r:?}");
    assert!(!base.join("trocada").exists());

    // Junção dentro da origem: recusado, e o destino desfeito.
    let fora = src
        .parent()
        .unwrap()
        .join(format!("ida-teste-copia-fora-{}", std::process::id()));
    std::fs::create_dir_all(&fora).unwrap();
    let st = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(src.join("atalho"))
        .arg(&fora)
        .output()
        .unwrap();
    assert!(st.status.success());
    let e2 = identity(&s(&src), total()).unwrap();
    let r = copy_verified(&s(&src), &s(&base.join("com-juncao")), &e2, &nao, &p);
    assert!(matches!(r, Err(Skip::Detour(_))), "{r:?}");
    assert!(!base.join("com-juncao").exists());

    std::fs::remove_dir(src.join("atalho")).ok();
    std::fs::remove_dir_all(&fora).ok();
    std::fs::remove_dir_all(&src).ok();
    std::fs::remove_dir_all(&base).ok();
}

/// Um arquivo da origem muda **durante** a cópia (um jogo aberto salvando):
/// a cópia é desfeita e a origem fica como está.
#[test]
fn source_changed_during_the_copy_is_undone() {
    let Some(base) = destino_base("mudou") else {
        return;
    };
    let src = origem("mudou");
    std::fs::write(src.join("grande.bin"), vec![9u8; 96 * 1024 * 1024]).unwrap();
    let e = identity(&s(&src), total() + 96 * 1024 * 1024).unwrap();
    let dest = base.join("jogo");
    let p = std::sync::Arc::new(CopyProgress::default());
    let (s1, d1, p1) = (s(&src), s(&dest), p.clone());
    let t = std::thread::spawn(move || copy_verified(&s1, &d1, &e, &AtomicBool::new(false), &p1));
    // Assim que a cópia começa, um arquivo pequeno da origem é alterado.
    while p.done.load(std::sync::atomic::Ordering::Relaxed) == 0 && !t.is_finished() {
        std::hint::spin_loop();
    }
    std::fs::write(src.join("sub").join("dados.pak"), b"salvo durante a copia").unwrap();
    let r = t.join().unwrap();
    assert!(matches!(r, Err(Skip::Changed(_))), "{r:?}");
    assert!(!dest.exists(), "a cópia foi desfeita");
    assert_eq!(
        std::fs::read(src.join("sub").join("dados.pak")).unwrap(),
        b"salvo durante a copia"
    );
    std::fs::remove_dir_all(&src).ok();
    std::fs::remove_dir_all(&base).ok();
}

/// Instalador trocado depois de baixado: recusado antes do pedido de
/// administrador (se não fosse, este teste abriria um UAC).
#[test]
fn tampered_installer_never_reaches_the_admin_prompt() {
    let f = std::env::temp_dir().join(format!("ida-instalador-{}.exe", std::process::id()));
    std::fs::write(&f, b"MZ trocado").unwrap();
    let r = ida_exec::start_installer(f.to_str().unwrap(), &[0; 32]);
    assert!(matches!(r, Err(ida_exec::Skip::Changed(_))), "{r:?}");
    assert!(f.exists());
    std::fs::remove_file(&f).unwrap();
    assert!(ida_exec::start_installer(f.to_str().unwrap(), &[0; 32]).is_err());
}

/// Datas e atributos vão junto, inclusive os das pastas.
#[test]
fn dates_and_attributes_are_kept() {
    use std::os::windows::fs::{FileTimesExt, MetadataExt, OpenOptionsExt};
    let Some(base) = destino_base("datas") else {
        return;
    };
    let src = origem("datas");
    let quando = |dias: u64| {
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_500_000_000 + dias * 86_400)
    };
    let datar = |p: &Path, dias: u64| {
        std::fs::OpenOptions::new()
            .access_mode(0x100) // FILE_WRITE_ATTRIBUTES
            .custom_flags(0x0200_0000) // FILE_FLAG_BACKUP_SEMANTICS (pastas)
            .open(p)
            .unwrap()
            .set_times(
                std::fs::FileTimes::new()
                    .set_created(quando(dias))
                    .set_modified(quando(dias + 1)),
            )
            .unwrap();
    };
    let itens = [
        "sub\\fundo\\vazio.txt",
        "sub\\fundo",
        "sub\\dados.pak",
        "sub",
        "jogo.exe",
        "",
    ];
    for (i, f) in itens.iter().enumerate() {
        datar(&src.join(f), i as u64 * 10);
    }
    let atributos = |p: &Path, a: &[&str]| {
        assert!(std::process::Command::new("attrib")
            .args(a)
            .arg(p)
            .status()
            .unwrap()
            .success())
    };
    atributos(&src.join("jogo.exe"), &["+R"]);
    atributos(&src.join("sub\\dados.pak"), &["+H", "+S", "-A"]);
    atributos(&src.join("sub\\fundo"), &["+H"]);

    let e = identity(&s(&src), total()).unwrap();
    let p = CopyProgress::default();
    let dest = base.join("jogo");
    copy_verified(&s(&src), &s(&dest), &e, &AtomicBool::new(false), &p).unwrap();
    const MANTIDOS: u32 = 0x1 | 0x2 | 0x4 | 0x20 | 0x10; // R, H, S, A e pasta
    for f in itens {
        let (a, b) = (
            std::fs::metadata(src.join(f)).unwrap(),
            std::fs::metadata(dest.join(f)).unwrap(),
        );
        assert_eq!(a.creation_time(), b.creation_time(), "criação: {f}");
        assert_eq!(a.last_write_time(), b.last_write_time(), "modificação: {f}");
        assert_eq!(
            a.file_attributes() & MANTIDOS,
            b.file_attributes() & MANTIDOS,
            "atributos: {f}"
        );
    }
    assert!(std::fs::metadata(dest.join("jogo.exe"))
        .unwrap()
        .permissions()
        .readonly());

    for r in [&src, &dest] {
        atributos(&r.join("jogo.exe"), &["-R"]);
        std::fs::remove_dir_all(r).unwrap();
    }
    std::fs::remove_dir_all(&base).ok();
}
