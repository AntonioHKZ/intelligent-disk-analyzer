//! As únicas chamadas de escrita do app até a Fase 5 (ADR 0010).
//!
//! Nada aqui valida caminhos: quem chama é `DataDir`, que já recusou destinos
//! fora da pasta de dados. O teste de `ida-policy` falha se uma API de escrita
//! aparecer em qualquer outro arquivo deste crate.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

/// Cria a pasta (e as intermediárias). Usado só para a raiz e subpastas já validadas.
pub(crate) fn create_dir(p: &Path) -> io::Result<()> {
    fs::create_dir_all(p)
}

/// Grava `bytes` em `dest` de forma atômica: arquivo temporário na mesma
/// pasta, gravado e sincronizado, depois trocado pelo destino.
pub(crate) fn write_atomic(tmp: &Path, dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let result = (|| {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(tmp, dest)
    })();
    if result.is_err() {
        // Não deixa o temporário para trás.
        let _ = fs::remove_file(tmp);
    }
    result
}

/// Apaga um arquivo dentro da pasta de dados.
pub(crate) fn erase(p: &Path) -> io::Result<()> {
    fs::remove_file(p)
}

/// Apaga uma pasta inteira. Junções e links saem sem serem seguidos.
pub(crate) fn erase_tree(p: &Path) -> io::Result<()> {
    fs::remove_dir_all(p)
}

/// Dá para criar arquivos em `dir`? Cria e apaga um arquivo vazio.
pub(crate) fn can_write_in(dir: &Path) -> bool {
    let p = dir.join(format!(".ida-{}.tmp", std::process::id()));
    let ok = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&p)
        .is_ok();
    ok && fs::remove_file(&p).is_ok()
}

/// Cria uma pasta que só a conta `sid`, os administradores e o SYSTEM acessam.
/// As permissões vão na criação: ela nunca existe aberta, nem por um instante.
#[cfg(windows)]
pub(crate) fn create_private_dir(p: &Path, sid: &str) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{
        ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
    use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;

    let sddl: Vec<u16> = format!("D:P(A;OICI;FA;;;{sid})(A;OICI;FA;;;BA)(A;OICI;FA;;;SY)")
        .encode_utf16()
        .chain([0])
        .collect();
    let w: Vec<u16> = p.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: cadeias terminadas em zero; o descritor é liberado depois do uso.
    unsafe {
        let mut sd = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let ok = CreateDirectoryW(w.as_ptr(), &sa);
        let e = io::Error::last_os_error();
        LocalFree(sd as *mut _);
        if ok == 0 {
            return Err(e);
        }
    }
    Ok(())
}
