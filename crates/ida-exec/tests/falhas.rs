//! A cópia verificada quando o destino falha no meio (Fase 6, etapa 4). Precisa
//! de um disco virtual NTFS só deste teste, que `.github/copia-falhas.ps1` cria
//! no CI: `IDA_TESTE_VHD` é o arquivo e `IDA_TESTE_VHD_LETRA` a unidade.
#![cfg(windows)]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use ida_exec::{copy_verified, identity, Copied, CopyProgress, Skip};

const ARQUIVOS: usize = 30;
const TAMANHO: usize = 10 * 1024 * 1024;

fn origem(nome: &str) -> PathBuf {
    let t = std::fs::canonicalize(std::env::temp_dir()).unwrap();
    let t = t.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
    let b = Path::new(&t).join(format!("ida-teste-falha-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&b);
    std::fs::create_dir_all(&b).unwrap();
    for i in 0..ARQUIVOS {
        std::fs::write(b.join(format!("{i:02}.pak")), vec![i as u8; TAMANHO]).unwrap();
    }
    b
}

/// Copia `src` para `dest` e chama `falha` assim que os primeiros bytes saírem.
fn copiar(src: &Path, dest: &str, falha: impl FnOnce()) -> Result<Copied, Skip> {
    let src = src.to_string_lossy().into_owned();
    let e = identity(&src, (ARQUIVOS * TAMANHO) as u64).unwrap();
    let p = Arc::new(CopyProgress::default());
    let (d, p1) = (dest.to_owned(), p.clone());
    let t = std::thread::spawn(move || copy_verified(&src, &d, &e, &AtomicBool::new(false), &p1));
    while p.done.load(Ordering::Relaxed) == 0 && !t.is_finished() {
        std::hint::spin_loop();
    }
    falha();
    t.join().unwrap()
}

fn intacta(src: &Path) {
    for i in 0..ARQUIVOS {
        let f = std::fs::read(src.join(format!("{i:02}.pak"))).unwrap();
        assert!(f.len() == TAMANHO && f.iter().all(|&b| b == i as u8), "{i}");
    }
}

fn livre(raiz: &str) -> u64 {
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let w: Vec<u16> = raiz.encode_utf16().chain([0]).collect();
    let mut n = 0;
    // SAFETY: raiz terminada em zero; saída de 64 bits.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            w.as_ptr(),
            &mut n,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    assert_ne!(ok, 0);
    n
}

/// Desconecta o disco virtual, como quem puxa o cabo.
fn desconectar(vhd: &str) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::Storage::Vhd::{
        DetachVirtualDisk, OpenVirtualDisk, VIRTUAL_DISK_ACCESS_DETACH, VIRTUAL_STORAGE_TYPE,
    };
    let w: Vec<u16> = vhd.encode_utf16().chain([0]).collect();
    // SAFETY: tipo zerado = descobrir pelo arquivo; caminho terminado em zero;
    // a alça é fechada aqui.
    unsafe {
        let tipo: VIRTUAL_STORAGE_TYPE = std::mem::zeroed();
        let mut h = std::mem::zeroed();
        let r = OpenVirtualDisk(
            &tipo,
            w.as_ptr(),
            VIRTUAL_DISK_ACCESS_DETACH,
            0,
            std::ptr::null(),
            &mut h,
        );
        assert_eq!(r, 0, "abrir o disco virtual");
        assert_eq!(DetachVirtualDisk(h, 0, 0), 0, "desconectar");
        CloseHandle(h);
    }
}

/// Um teste só, em ordem: o disco cheio primeiro, o disco removido por último.
#[test]
#[ignore = "precisa do disco virtual de .github/copia-falhas.ps1"]
fn failing_destination_never_costs_the_source() {
    let vhd = std::env::var("IDA_TESTE_VHD").unwrap();
    let letra = std::env::var("IDA_TESTE_VHD_LETRA").unwrap();
    let raiz = format!(r"{letra}:\");
    let mae = format!("{raiz}Jogos");

    // Disco cheio: havia espaço no começo; outro programa ocupa tudo no meio.
    let src = origem("cheio");
    let antes = livre(&raiz);
    let outro = format!("{raiz}outro-programa.bin");
    let r = copiar(&src, &format!(r"{mae}\cheio"), || {
        let f = std::fs::File::create(&outro).unwrap();
        // A cópia continua escrevendo enquanto isto mede: tenta até caber.
        while f
            .set_len(livre(&raiz).saturating_sub(4 * 1024 * 1024))
            .is_err()
        {}
    });
    println!("disco cheio: {r:?}");
    assert!(
        matches!(&r, Err(Skip::Failed(m)) if !m.contains("incompleta")),
        "{r:?}"
    );
    assert!(!Path::new(&mae).exists(), "a cópia e a pasta criada saem");
    assert!(
        Path::new(&outro).exists(),
        "o arquivo do outro programa fica"
    );
    intacta(&src);
    std::fs::remove_file(&outro).unwrap();
    assert!(
        livre(&raiz) + 4 * 1024 * 1024 > antes,
        "nada ocupando espaço"
    );

    // Arquivo alheio aparece dentro do destino durante a cópia: ela falha, e o
    // arquivo não é apagado junto com o que a cópia criou.
    let dest = format!(r"{mae}\alheio");
    let alheio = format!(r"{dest}\{:02}.pak", ARQUIVOS - 1);
    let r = copiar(&src, &dest, || std::fs::write(&alheio, b"meu").unwrap());
    println!("arquivo alheio: {r:?}");
    assert!(
        matches!(&r, Err(Skip::Failed(m)) if m.contains("incompleta")),
        "{r:?}"
    );
    assert_eq!(std::fs::read(&alheio).unwrap(), b"meu");
    assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 1);
    intacta(&src);
    std::fs::remove_dir_all(&mae).unwrap();

    // Sem falha nenhuma, no mesmo disco: a conferência sem cache aceita.
    let r = copiar(&src, &format!(r"{mae}\inteira"), || {});
    assert_eq!(r.unwrap().files, ARQUIVOS as u64);
    std::fs::remove_dir_all(&mae).unwrap();

    // Disco removido no meio: a cópia falha e avisa; a origem está inteira.
    let r = copiar(&src, &format!(r"{mae}\removido"), || desconectar(&vhd));
    println!("disco removido: {r:?}");
    assert!(
        matches!(&r, Err(Skip::Failed(m)) if m.contains("incompleta")),
        "{r:?}"
    );
    assert!(!Path::new(&raiz).exists());
    intacta(&src);
    std::fs::remove_dir_all(&src).unwrap();
}
