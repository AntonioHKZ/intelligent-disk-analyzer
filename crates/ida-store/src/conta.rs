//! Uma pasta de dados para cada conta do Windows (ADR 0004): `contas\<SID>`,
//! que só a própria conta, os administradores e o SYSTEM leem e alteram. As
//! análises trazem nomes de pastas pessoais, e o mesmo programa instalado
//! serve a todas as contas do computador.

use std::path::Path;

#[cfg(windows)]
use crate::Refusal;
use crate::{guarded, is_reparse, validate, DataDir, StoreError};

impl DataDir {
    /// Abre (criando, se preciso) a pasta da conta atual dentro de `root`.
    #[cfg(windows)]
    pub fn open_for_account(root: &Path) -> Result<DataDir, StoreError> {
        if !root.is_absolute() {
            return Err(StoreError::Refused(Refusal::NotRelative));
        }
        let sid = sys::user_sid()?;
        guarded::create_dir(root)?;
        check_owner(root, &sid)?;
        let own = root.join(&sid);
        match guarded::create_private_dir(&own, &sid) {
            Err(e) if e.kind() != std::io::ErrorKind::AlreadyExists => return Err(e.into()),
            _ => {}
        }
        // Qualquer conta pode criar pastas em `contas\`: uma criada por outra,
        // com o nome desta, seria legível por ela.
        check_owner(&own, &sid)?;
        DataDir::open(&own)
    }

    #[cfg(not(windows))]
    pub fn open_for_account(root: &Path) -> Result<DataDir, StoreError> {
        DataDir::open(root)
    }
}

/// `dir` não é junção e pertence a esta conta ou à administração.
#[cfg(windows)]
fn check_owner(dir: &Path, sid: &str) -> Result<(), StoreError> {
    if is_reparse(&std::fs::symlink_metadata(dir)?) {
        return Err(StoreError::Refused(Refusal::ReparsePoint));
    }
    if !sys::has_acls(dir) {
        return Ok(()); // exFAT e FAT: não há dono nem permissões
    }
    let owner = sys::owner(dir)?;
    if owner == sid || owner == "S-1-5-32-544" || owner == "S-1-5-18" {
        Ok(())
    } else {
        Err(StoreError::Refused(Refusal::Owner))
    }
}

/// Passa para `to` os dados da versão 0.1.0-beta.1, que ficavam direto em
/// `data\`, e apaga a pasta antiga. Só quem pode gravar nela é o dono dos dados;
/// para as outras contas, nada acontece. Um arquivo só sai da pasta antiga
/// depois de gravado e relido na nova; o que já existe na nova não é trocado.
/// Devolve quantos arquivos passaram.
pub fn migrate(from: &Path, to: &DataDir) -> Result<usize, StoreError> {
    match std::fs::symlink_metadata(from) {
        Ok(m) if m.is_dir() && !is_reparse(&m) => {}
        _ => return Ok(0),
    }
    if !guarded::can_write_in(from) {
        return Ok(0);
    }
    let (mut moved, mut left) = (0, false);
    let mut stack = vec![from.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for e in std::fs::read_dir(&dir)? {
            let path = e?.path();
            let meta = std::fs::symlink_metadata(&path)?;
            let Ok(rel) = path.strip_prefix(from) else {
                continue;
            };
            // O cache da janela e os instaladores baixados não fazem falta.
            if rel == Path::new("webview") || path.extension().is_some_and(|x| x == "exe") {
                continue;
            }
            if is_reparse(&meta) || validate(rel).is_err() {
                left = true;
            } else if meta.is_dir() {
                stack.push(path);
            } else if to.root().join(rel).exists() {
                left = true;
            } else {
                let bytes = std::fs::read(&path)?;
                to.write(rel, &bytes)?;
                if to.read(rel)? != bytes {
                    return Err(StoreError::Invalid(format!(
                        "{} não foi copiado certo",
                        rel.display()
                    )));
                }
                guarded::erase(&path)?;
                moved += 1;
            }
        }
    }
    if !left {
        // O instalador que acabou de rodar pode ainda estar aberto lá dentro:
        // o que não sair agora sai na próxima abertura.
        let _ = guarded::erase_tree(from);
    }
    Ok(moved)
}

#[cfg(windows)]
mod sys {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenUser, OWNER_SECURITY_INFORMATION, PSID, TOKEN_QUERY, TOKEN_USER,
    };
    use windows_sys::Win32::Storage::FileSystem::{GetVolumeInformationW, GetVolumePathNameW};
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain([0]).collect()
    }

    /// SID em texto. `sid` precisa ser válido.
    unsafe fn text(sid: PSID) -> io::Result<String> {
        let mut s: *mut u16 = null_mut();
        // SAFETY: SID válido pelo chamador; a cadeia devolvida é liberada aqui.
        unsafe {
            if ConvertSidToStringSidW(sid, &mut s) == 0 {
                return Err(io::Error::last_os_error());
            }
            let n = (0..).take_while(|&i| *s.add(i) != 0).count();
            let out = String::from_utf16_lossy(std::slice::from_raw_parts(s, n));
            LocalFree(s as *mut _);
            Ok(out)
        }
    }

    /// A conta deste processo.
    pub fn user_sid() -> io::Result<String> {
        // SAFETY: token do próprio processo, só para consulta e fechado aqui; o
        // buffer, alinhado a 8 bytes, tem o tamanho pedido pelo sistema.
        unsafe {
            let mut token: HANDLE = null_mut();
            if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
                return Err(io::Error::last_os_error());
            }
            let mut len = 0u32;
            GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len);
            let mut buf = vec![0u64; (len as usize).div_ceil(8)];
            let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len);
            let e = io::Error::last_os_error();
            CloseHandle(token);
            if ok == 0 {
                return Err(e);
            }
            text((*(buf.as_ptr() as *const TOKEN_USER)).User.Sid)
        }
    }

    pub fn owner(p: &Path) -> io::Result<String> {
        let w = wide(p);
        let (mut sid, mut sd): (PSID, _) = (null_mut(), null_mut());
        // SAFETY: caminho terminado em zero; `sid` aponta para dentro do
        // descritor, liberado depois do uso.
        unsafe {
            let st = GetNamedSecurityInfoW(
                w.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut sid,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut sd,
            );
            if st != 0 {
                return Err(io::Error::from_raw_os_error(st as i32));
            }
            let r = text(sid);
            LocalFree(sd as *mut _);
            r
        }
    }

    /// O volume guarda dono e permissões? Na dúvida, sim (e a conferência decide).
    pub fn has_acls(p: &Path) -> bool {
        const FILE_PERSISTENT_ACLS: u32 = 8;
        let w = wide(p);
        let mut vol = [0u16; 512];
        let mut flags = 0u32;
        // SAFETY: buffers locais com os tamanhos informados.
        let ok = unsafe {
            GetVolumePathNameW(w.as_ptr(), vol.as_mut_ptr(), vol.len() as u32) != 0
                && GetVolumeInformationW(
                    vol.as_ptr(),
                    null_mut(),
                    0,
                    null_mut(),
                    null_mut(),
                    &mut flags,
                    null_mut(),
                    0,
                ) != 0
        };
        !ok || flags & FILE_PERSISTENT_ACLS != 0
    }
}
