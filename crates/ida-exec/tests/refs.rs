//! O executor num volume ReFS de verdade, onde o identificador de arquivo tem
//! 128 bits. `.github/volumes.ps1` cria o disco virtual no CI e informa a
//! unidade em `IDA_TESTE_REFS_LETRA`.
#![cfg(windows)]

use std::collections::HashSet;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use ida_exec::{copy_verified, identity, recycle, CopyProgress, Skip};

#[test]
#[ignore = "precisa do disco virtual de .github/volumes.ps1"]
fn executor_on_refs() {
    let letra = std::env::var("IDA_TESTE_REFS_LETRA").unwrap();
    let base = format!(r"{letra}:\ida-refs");
    std::fs::create_dir_all(&base).unwrap();

    // Cada item tem um identificador próprio.
    let mut ids = HashSet::new();
    for i in 0..2000 {
        let f = format!(r"{base}\{i}.bin");
        std::fs::write(&f, b"x").unwrap();
        assert!(ids.insert(identity(&f, 1).unwrap().file_id), "{f} repetido");
    }

    // Pasta trocada por outra com o mesmo nome depois da simulação: fica.
    let pasta = format!(r"{base}\pasta");
    std::fs::create_dir(&pasta).unwrap();
    let e = identity(&pasta, 0).unwrap();
    std::fs::rename(&pasta, format!(r"{base}\antiga")).unwrap();
    std::fs::create_dir(&pasta).unwrap();
    let r = recycle(&pasta, &e);
    assert!(matches!(r, Err(Skip::Changed(_))), "{r:?}");
    assert!(Path::new(&pasta).is_dir());

    // O item certo vai para a Lixeira (ou é recusado, nunca apagado de vez).
    let f = format!(r"{base}\0.bin");
    let antes = ida_exec::recycle_bin(letra.chars().next().unwrap());
    let r = recycle(&f, &identity(&f, 1).unwrap());
    let depois = ida_exec::recycle_bin(letra.chars().next().unwrap());
    println!("Lixeira no ReFS: {r:?}; {antes:?} -> {depois:?}");
    assert_eq!(r, Ok(()));
    assert!(
        depois.unwrap().1 > antes.map_or(0, |a| a.1),
        "não está na Lixeira"
    );

    // Jogos e programas só são copiados para NTFS.
    let t = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    let t = t.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
    let src = format!(r"{t}\ida-refs-{}", std::process::id());
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(format!(r"{src}\a"), b"x").unwrap();
    let r = copy_verified(
        &src,
        &format!(r"{letra}:\Jogos\a"),
        &identity(&src, 1).unwrap(),
        &AtomicBool::new(false),
        &CopyProgress::default(),
    );
    assert!(matches!(r, Err(Skip::Refused(_))), "{r:?}");
    assert!(!Path::new(&format!(r"{letra}:\Jogos")).exists());
    std::fs::remove_dir_all(&src).unwrap();
}
