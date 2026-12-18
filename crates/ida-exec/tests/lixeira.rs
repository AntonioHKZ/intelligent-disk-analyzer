//! Mover para a Lixeira de verdade (Fase 5, ADR 0015), com os ataques: pasta
//! trocada por junção, item trocado, item alterado, item em uso. Os arquivos
//! de teste vão para a Lixeira de quem roda: por isso só rodam no CI ou com
//! `IDA_TESTE_LIXEIRA=1`.
#![cfg(windows)]

use std::path::{Path, PathBuf};

use ida_exec::{identity, recycle, Skip};

/// Todos estes testes mexem na mesma Lixeira (e um muda a configuração dela):
/// rodam um de cada vez.
static UM_POR_VEZ: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn vez() -> std::sync::MutexGuard<'static, ()> {
    UM_POR_VEZ.lock().unwrap_or_else(|e| e.into_inner())
}

fn liberado() -> bool {
    let ok = std::env::var_os("CI").is_some() || std::env::var_os("IDA_TESTE_LIXEIRA").is_some();
    if !ok {
        eprintln!(
            "pulado: defina IDA_TESTE_LIXEIRA=1 (os arquivos de teste vão para a sua Lixeira)"
        );
    }
    ok
}

/// Pasta de teste com caminho longo (sem nomes curtos 8.3).
fn base(nome: &str) -> PathBuf {
    let t = std::env::temp_dir();
    let t = std::fs::canonicalize(&t).unwrap_or(t);
    let s = t.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
    let b = Path::new(&s).join(format!("ida-teste-lixeira-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&b);
    std::fs::create_dir_all(&b).unwrap();
    b
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

#[test]
fn file_and_folder_go_to_the_recycle_bin() {
    let _vez = vez();
    if !liberado() {
        return;
    }
    let b = base("ok");
    let f = b.join("a.bin");
    std::fs::write(&f, vec![1u8; 10_000]).unwrap();
    let e = identity(&s(&f), 10_000).unwrap();
    assert_eq!(recycle(&s(&f), &e), Ok(()));
    assert!(!f.exists());

    let d = b.join("pasta");
    std::fs::create_dir_all(d.join("sub")).unwrap();
    std::fs::write(d.join("sub").join("x.txt"), b"x").unwrap();
    let e = identity(&s(&d), 1).unwrap();
    assert!(e.dir);
    assert_eq!(recycle(&s(&d), &e), Ok(()));
    assert!(!d.exists());
    std::fs::remove_dir_all(&b).ok();
}

#[test]
fn changed_replaced_or_in_use_items_stay() {
    let _vez = vez();
    if !liberado() {
        return;
    }
    let b = base("mudou");
    let f = b.join("a.bin");
    std::fs::write(&f, vec![1u8; 1000]).unwrap();
    let e = identity(&s(&f), 1000).unwrap();

    // Alterado depois da simulação.
    std::fs::write(&f, vec![2u8; 2000]).unwrap();
    assert!(matches!(recycle(&s(&f), &e), Err(Skip::Changed(_))));
    assert!(f.exists());

    // Trocado por outro arquivo com o mesmo nome.
    let e = identity(&s(&f), 2000).unwrap();
    std::fs::remove_file(&f).unwrap();
    std::fs::write(&f, vec![2u8; 2000]).unwrap();
    assert!(matches!(recycle(&s(&f), &e), Err(Skip::Changed(_))));
    assert!(f.exists());

    // Em uso por um programa que não permite exclusão.
    let e = identity(&s(&f), 2000).unwrap();
    // (O `File::open` do Rust permite exclusão; um programa que trava o arquivo, não.)
    let aberto = {
        use std::os::windows::fs::OpenOptionsExt;
        std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1 /* só leitura */)
            .open(&f)
            .unwrap()
    };
    assert!(matches!(recycle(&s(&f), &e), Err(Skip::InUse(_))));
    drop(aberto);
    assert!(f.exists());

    // Não existe mais.
    std::fs::remove_file(&f).unwrap();
    assert_eq!(recycle(&s(&f), &e), Err(Skip::NotFound));
    std::fs::remove_dir_all(&b).ok();
}

/// O ataque clássico: depois da simulação, a pasta vira uma junção que aponta
/// para outro lugar com um arquivo de mesmo nome. Nada pode sair de lá.
#[test]
fn junction_swap_after_simulation_is_refused() {
    let _vez = vez();
    if !liberado() {
        return;
    }
    let b = base("juncao");
    let pasta = b.join("Downloads");
    let alvo = b.join("Importante");
    std::fs::create_dir_all(&pasta).unwrap();
    std::fs::create_dir_all(&alvo).unwrap();
    std::fs::write(pasta.join("a.bin"), vec![7u8; 4096]).unwrap();
    std::fs::write(alvo.join("a.bin"), vec![7u8; 4096]).unwrap();
    let f = pasta.join("a.bin");
    let e = identity(&s(&f), 4096).unwrap();

    std::fs::remove_dir_all(&pasta).unwrap();
    let st = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .arg(&pasta)
        .arg(&alvo)
        .output()
        .unwrap();
    assert!(st.status.success());
    let r = recycle(&s(&f), &e);
    assert!(matches!(r, Err(Skip::Detour(_))), "{r:?}");
    assert!(
        alvo.join("a.bin").exists(),
        "o arquivo do outro lugar continua lá"
    );
    std::fs::remove_dir(&pasta).ok();
    std::fs::remove_dir_all(&b).ok();
}

/// O executor trava as pastas do caminho (abertas sem compartilhar exclusão)
/// e mantém o item aberto durante a operação; o Windows ainda assim consegue
/// mover o item para a Lixeira, e a pasta fica.
#[test]
fn recycling_with_locked_parents_keeps_the_folder() {
    let _vez = vez();
    if !liberado() {
        return;
    }
    let b = base("trava");
    let pasta = b.join("Downloads");
    std::fs::create_dir_all(&pasta).unwrap();
    std::fs::write(pasta.join("a.bin"), b"x").unwrap();
    let e = identity(&s(&pasta.join("a.bin")), 1).unwrap();
    // Sem trava: renomear funciona (controle do teste).
    std::fs::rename(&pasta, b.join("D2")).unwrap();
    std::fs::rename(b.join("D2"), &pasta).unwrap();
    // A operação de verdade termina com o arquivo na Lixeira e a pasta intacta.
    assert_eq!(recycle(&s(&pasta.join("a.bin")), &e), Ok(()));
    assert!(pasta.exists());
    std::fs::remove_dir_all(&b).ok();
}

/// Só no CI (máquina descartável): esvaziar a Lixeira e mudar a configuração
/// dela nunca roda no computador de quem desenvolve.
fn so_no_ci() -> bool {
    let ok = std::env::var_os("CI").is_some();
    if !ok {
        eprintln!("pulado: só no CI (mexe na Lixeira inteira)");
    }
    ok
}

#[test]
fn offline_file_is_treated_as_cloud_and_stays() {
    let _vez = vez();
    if !liberado() {
        return;
    }
    use windows_sys::Win32::Storage::FileSystem::{
        SetFileAttributesW, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_OFFLINE,
    };
    let b = base("nuvem");
    let f = b.join("nuvem.bin");
    std::fs::write(&f, b"x").unwrap();
    let e = identity(&s(&f), 1).unwrap();
    let w: Vec<u16> = s(&f).encode_utf16().chain([0]).collect();
    // SAFETY: caminho terminado em zero (só no teste).
    assert_ne!(
        unsafe { SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_ARCHIVE) },
        0
    );
    assert_eq!(recycle(&s(&f), &e), Err(Skip::Cloud));
    assert!(f.exists());
    std::fs::remove_dir_all(&b).ok();
}

#[test]
fn real_long_path_is_skipped_not_deleted() {
    let _vez = vez();
    if !liberado() {
        return;
    }
    let b = base("longo");
    let mut d = b.clone();
    for i in 0..6 {
        d = d.join(format!(
            "pasta-com-nome-comprido-{i}-xxxxxxxxxxxxxxxxxxxxxxxx"
        ));
    }
    let long = |p: &Path| PathBuf::from(format!(r"\\?\{}", p.display()));
    std::fs::create_dir_all(long(&d)).unwrap();
    let f = d.join("a.bin");
    std::fs::write(long(&f), b"x").unwrap();
    assert!(s(&f).len() >= 260);
    let e = ida_exec::Expect {
        total: 1,
        ..Default::default()
    };
    assert_eq!(recycle(&s(&f), &e), Err(Skip::TooLong));
    assert!(long(&f).exists());
    std::fs::remove_dir_all(long(&b)).ok();
}

#[test]
fn component_cleanup_needs_admin() {
    let _vez = vez();
    if !ida_exec::is_elevated() {
        assert_eq!(ida_exec::clean_component_store(), Err(Skip::NeedsAdmin));
    } else {
        eprintln!("elevado: a limpeza de verdade leva minutos e não roda nos testes");
    }
}

#[test]
fn recycle_bin_is_readable() {
    let _vez = vez();
    assert!(ida_exec::recycle_bin('C').is_some());
    assert!(ida_exec::recycle_bin('1').is_none());
    assert!(ida_exec::empty_recycle_bin('1').is_err());
}

#[test]
fn emptying_the_recycle_bin_ci_only() {
    let _vez = vez();
    if !so_no_ci() {
        return;
    }
    let b = base("esvaziar");
    let f = b.join("a.bin");
    std::fs::write(&f, vec![3u8; 50_000]).unwrap();
    let e = identity(&s(&f), 50_000).unwrap();
    assert_eq!(recycle(&s(&f), &e), Ok(()));
    let antes = ida_exec::recycle_bin('C').unwrap();
    assert!(antes.1 >= 1);
    let saiu = ida_exec::empty_recycle_bin('C').unwrap();
    assert!(saiu >= 50_000, "{saiu}");
    assert_eq!(ida_exec::recycle_bin('C').unwrap().1, 0);
    std::fs::remove_dir_all(&b).ok();
}

#[test]
fn nuke_on_delete_recycle_bin_refuses_ci_only() {
    let _vez = vez();
    if !so_no_ci() {
        return;
    }
    use windows_sys::Win32::Storage::FileSystem::GetVolumeNameForVolumeMountPointW;
    let b = base("nuke");
    let f = b.join("a.bin");
    std::fs::write(&f, b"x").unwrap();
    let e = identity(&s(&f), 1).unwrap();
    let drive = s(&f).chars().next().unwrap();
    let root: Vec<u16> = format!("{drive}:\\").encode_utf16().chain([0]).collect();
    let mut buf = [0u16; 64];
    // SAFETY: buffer de 64 posições (só no teste).
    assert_ne!(
        unsafe { GetVolumeNameForVolumeMountPointW(root.as_ptr(), buf.as_mut_ptr(), 64) },
        0
    );
    let nome = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap()]);
    let guid = &nome[nome.find('{').unwrap()..nome.len() - 1];
    let key =
        format!(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}");
    let reg = |args: &[&str]| {
        std::process::Command::new("reg")
            .args(args)
            .output()
            .unwrap()
    };
    assert!(reg(&[
        "add",
        &key,
        "/v",
        "NukeOnDelete",
        "/t",
        "REG_DWORD",
        "/d",
        "1",
        "/f"
    ])
    .status
    .success());
    let r = recycle(&s(&f), &e);
    reg(&[
        "add",
        &key,
        "/v",
        "NukeOnDelete",
        "/t",
        "REG_DWORD",
        "/d",
        "0",
        "/f",
    ]);
    assert!(matches!(r, Err(Skip::Bin(_))), "{r:?}");
    assert!(f.exists(), "nada apagado de vez");
    std::fs::remove_dir_all(&b).ok();
}

/// Autoproteção: nem a pasta do programa em execução nem nada dentro dela.
#[test]
fn the_program_folder_is_never_touched() {
    let _vez = vez();
    let exe = std::env::current_exe().unwrap();
    let pasta = exe.parent().unwrap();
    let e = ida_exec::Expect::default();
    for p in [
        pasta.to_path_buf(),
        exe.clone(),
        pasta.parent().unwrap().to_path_buf(),
    ] {
        let r = recycle(&s(&p), &e);
        assert!(
            matches!(r, Err(Skip::Refused(_)) | Err(Skip::TooLong)),
            "{}: {r:?}",
            p.display()
        );
    }
}
