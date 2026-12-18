//! Verificações antes de elevar o auxiliar (ADR 0004).
//!
//! Elevar um executável que alguém sem administrador consegue trocar (ou ao
//! lado do qual consegue plantar uma DLL) daria administrador a esse alguém.
//! Antes do UAC, conferimos o executável, a pasta dele e as pastas acima:
//! - volume com ACLs (NTFS ou ReFS);
//! - dono e permissões só de SYSTEM, Administradores ou TrustedInstaller para
//!   tudo o que permite alterar, apagar, renomear ou mudar a ACL.
//!
//! Na dúvida (ACL nula, tipo de entrada desconhecido), recusa.
//! Pendente para a Fase 7: assinatura digital do executável (ADR 0004 c).

use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

/// SIDs que podem controlar os arquivos de um programa elevado.
pub const TRUSTED_SIDS: &[&str] = &[
    "S-1-5-18",                                                       // SYSTEM
    "S-1-5-32-544",                                                   // Administradores
    "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464", // TrustedInstaller
];

// Bits de direitos de acesso, só para AVALIAR entradas de ACL (nunca para
// pedir acesso). Nomes próprios, diferentes das constantes do Windows, para
// que o `ida-policy` continue achando qualquer pedido de escrita de verdade.
const RIGHT_ADD_FILE: u32 = 0x0002; // dados de arquivo / criar arquivo em pasta
const RIGHT_ADD_SUBDIR: u32 = 0x0004; // acrescentar dados / criar subpasta
const RIGHT_EXT_ATTRS: u32 = 0x0010;
const RIGHT_DELETE_CHILD: u32 = 0x0040;
const RIGHT_ATTRS: u32 = 0x0100;
const RIGHT_DELETE: u32 = 0x0001_0000;
const RIGHT_CHANGE_DACL: u32 = 0x0004_0000;
const RIGHT_CHANGE_OWNER: u32 = 0x0008_0000;
const RIGHT_GEN_ALL: u32 = 0x1000_0000;
const RIGHT_GEN_MODIFY: u32 = 0x4000_0000;

/// Papel do objeto no caminho até o executável.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// O próprio executável: nada que altere o conteúdo ou a ACL.
    Executable,
    /// A pasta do executável: também não pode receber arquivos (DLL plantada).
    Folder,
    /// Pastas acima: não pode apagar/renomear filhos nem a si mesma, nem mudar a ACL.
    Ancestor,
    /// Raiz da unidade: como as pastas acima, mas "apagar a si mesma" não
    /// conta, porque uma raiz não pode ser apagada nem renomeada. O Windows dá
    /// esse direito a Usuários autenticados em toda unidade que não é a dele.
    VolumeRoot,
}

/// Direitos que tornam o objeto inseguro quando dados a um SID não confiável.
pub fn dangerous_mask(role: Role) -> u32 {
    let always =
        RIGHT_DELETE | RIGHT_CHANGE_DACL | RIGHT_CHANGE_OWNER | RIGHT_GEN_ALL | RIGHT_GEN_MODIFY;
    match role {
        Role::Executable => {
            always | RIGHT_ADD_FILE | RIGHT_ADD_SUBDIR | RIGHT_EXT_ATTRS | RIGHT_ATTRS
        }
        Role::Folder => always | RIGHT_ADD_FILE | RIGHT_ADD_SUBDIR | RIGHT_DELETE_CHILD,
        Role::Ancestor => always | RIGHT_DELETE_CHILD,
        Role::VolumeRoot => (always | RIGHT_DELETE_CHILD) & !RIGHT_DELETE,
    }
}

#[derive(Debug)]
pub enum TrustError {
    /// Volume sem ACLs (FAT, exFAT) ou desconhecido.
    NoAcls(String),
    /// Unidade removível ou de rede: o conteúdo e as permissões podem ser
    /// alterados por outro computador.
    NotLocal,
    /// Um SID não confiável pode alterar o objeto.
    Writable {
        path: PathBuf,
        sid: String,
        mask: u32,
    },
    /// O dono não é confiável (o dono sempre pode mudar a ACL).
    Owner {
        path: PathBuf,
        sid: String,
    },
    /// ACL nula (todos podem tudo) ou entrada que não sabemos avaliar.
    Unverifiable {
        path: PathBuf,
        why: &'static str,
    },
    Io(io::Error),
}

impl fmt::Display for TrustError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            TrustError::NoAcls(fs) => write!(f, "o auxiliar está num volume sem permissões ({fs})"),
            TrustError::NotLocal => {
                f.write_str("o auxiliar está numa unidade removível ou de rede")
            }
            TrustError::Writable { path, sid, mask } => write!(
                f,
                "{} pode ser alterado por {sid} (direitos {mask:#x})",
                path.display()
            ),
            TrustError::Owner { path, sid } => {
                write!(
                    f,
                    "{} pertence a {sid}, não a um administrador",
                    path.display()
                )
            }
            TrustError::Unverifiable { path, why } => {
                write!(f, "não foi possível verificar {}: {why}", path.display())
            }
            TrustError::Io(e) => write!(f, "erro ao ler permissões: {e}"),
        }
    }
}

impl std::error::Error for TrustError {}

impl From<io::Error> for TrustError {
    fn from(e: io::Error) -> Self {
        TrustError::Io(e)
    }
}

/// Uma entrada de permissão já interpretada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Entry {
    Allow {
        sid: String,
        mask: u32,
    },
    /// Negações só restringem: não tornam o objeto inseguro.
    Deny,
    /// Entrada só para herança: não vale para o próprio objeto, mas vale para o
    /// que for criado dentro dele.
    InheritOnly {
        sid: String,
        mask: u32,
    },
    /// Tipo de permissão que não sabemos avaliar.
    Unknown,
}

/// Decide se um objeto é seguro a partir do dono e das entradas (puro, testável).
pub fn judge(
    path: &Path,
    role: Role,
    owner: &str,
    dacl: Option<&[Entry]>,
) -> Result<(), TrustError> {
    if !TRUSTED_SIDS.contains(&owner) {
        return Err(TrustError::Owner {
            path: path.into(),
            sid: owner.into(),
        });
    }
    let Some(entries) = dacl else {
        return Err(TrustError::Unverifiable {
            path: path.into(),
            why: "ACL nula: todos têm acesso total",
        });
    };
    let bad = dangerous_mask(role);
    for e in entries {
        match e {
            Entry::Allow { sid, mask }
                if mask & bad != 0 && !TRUSTED_SIDS.contains(&sid.as_str()) =>
            {
                return Err(TrustError::Writable {
                    path: path.into(),
                    sid: sid.clone(),
                    mask: *mask,
                });
            }
            Entry::Unknown => {
                return Err(TrustError::Unverifiable {
                    path: path.into(),
                    why: "tipo de permissão desconhecido",
                });
            }
            _ => {}
        }
    }
    Ok(())
}

/// Confere o executável, sua pasta e as pastas acima (ADR 0004). Devolve o
/// caminho conferido, sem junções: é ele que precisa ser iniciado, e não o
/// original, que pode passar por uma junção trocada depois.
pub fn check_executable(exe: &Path) -> Result<PathBuf, TrustError> {
    let real = std::fs::canonicalize(exe)?;
    let texto = real.to_string_lossy();
    let exe = PathBuf::from(texto.strip_prefix(r"\\?\").unwrap_or(&texto));
    if !sys::is_fixed(&exe) {
        return Err(TrustError::NotLocal);
    }
    let fs = sys::volume_fs(&exe).unwrap_or_default();
    if fs != "NTFS" && fs != "ReFS" {
        return Err(TrustError::NoAcls(if fs.is_empty() {
            "desconhecido".into()
        } else {
            fs
        }));
    }
    let mut role = Role::Executable;
    let mut cur: Option<&Path> = Some(&exe);
    while let Some(p) = cur {
        let (owner, dacl) = sys::security(p)?;
        judge(p, role, &owner, dacl.as_deref())?;
        cur = p.parent();
        role = match (role, cur.and_then(Path::parent)) {
            (Role::Executable, _) => Role::Folder,
            (_, None) => Role::VolumeRoot,
            _ => Role::Ancestor,
        };
    }
    check_siblings(&exe)?;
    Ok(exe)
}

/// Uma pasta onde um programa elevado pode criar e executar arquivos: só
/// administradores alteram a pasta **e o que for criado nela**. O
/// `Windows\Temp`, por exemplo, não serve: Usuários podem pôr arquivos nele e
/// nas subpastas dos outros.
pub fn check_private_folder(folder: &Path) -> Result<(), TrustError> {
    let (owner, dacl) = sys::security(folder)?;
    judge(folder, Role::Folder, &owner, dacl.as_deref())?;
    judge_inherited(folder, dacl.as_deref().unwrap_or_default())
}

fn judge_inherited(path: &Path, dacl: &[Entry]) -> Result<(), TrustError> {
    // O "proprietário criador" vira quem cria, que aqui é o próprio administrador.
    const CREATOR_OWNER: &str = "S-1-3-0";
    let bad = dangerous_mask(Role::Folder) | dangerous_mask(Role::Executable);
    for e in dacl {
        if let Entry::InheritOnly { sid, mask } = e {
            if mask & bad != 0 && sid != CREATOR_OWNER && !TRUSTED_SIDS.contains(&sid.as_str()) {
                return Err(TrustError::Writable {
                    path: path.into(),
                    sid: sid.clone(),
                    mask: *mask,
                });
            }
        }
    }
    Ok(())
}

/// O que o Windows carregaria da pasta do executável antes do código dele
/// rodar (DLLs, `.local`, `.manifest`). A pasta fechada impede arquivos novos,
/// mas não os plantados antes da instalação: esses têm dono ou permissões do
/// usuário.
fn check_siblings(exe: &Path) -> Result<(), TrustError> {
    let (Some(folder), Some(name)) = (exe.parent(), exe.file_name()) else {
        return Ok(());
    };
    let name = name.to_string_lossy().to_lowercase();
    for e in std::fs::read_dir(folder)? {
        let e = e?;
        let other = e.file_name().to_string_lossy().to_lowercase();
        if other.ends_with(".dll") || (other != name && other.starts_with(&name)) {
            let (owner, dacl) = sys::security(&e.path())?;
            judge(&e.path(), Role::Executable, &owner, dacl.as_deref())?;
        }
    }
    Ok(())
}

#[cfg(windows)]
mod sys {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    use windows_sys::Win32::Foundation::{LocalFree, ERROR_SUCCESS};
    use windows_sys::Win32::Security::Authorization::{
        ConvertSidToStringSidW, GetNamedSecurityInfoW, SE_FILE_OBJECT,
    };
    use windows_sys::Win32::Security::{
        GetAce, ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION,
        OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR, PSID,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetVolumeInformationW, GetVolumePathNameW,
    };

    use super::Entry;

    const INHERIT_ONLY_ACE: u8 = 0x08;

    fn wide(p: &Path) -> Vec<u16> {
        p.as_os_str().encode_wide().chain([0]).collect()
    }

    pub fn volume_fs(p: &Path) -> Option<String> {
        let w = wide(p);
        let mut vol = [0u16; 512];
        let mut fs = [0u16; 64];
        // SAFETY: buffers locais com tamanhos informados.
        unsafe {
            if GetVolumePathNameW(w.as_ptr(), vol.as_mut_ptr(), vol.len() as u32) == 0 {
                return None;
            }
            if GetVolumeInformationW(
                vol.as_ptr(),
                std::ptr::null_mut(),
                0,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs.as_mut_ptr(),
                fs.len() as u32,
            ) == 0
            {
                return None;
            }
        }
        let n = fs.iter().position(|&c| c == 0).unwrap_or(fs.len());
        Some(String::from_utf16_lossy(&fs[..n]))
    }

    /// Disco fixo deste computador, com letra de unidade.
    pub fn is_fixed(p: &Path) -> bool {
        const DRIVE_FIXED: u32 = 3;
        let w = wide(p);
        if w.get(1) != Some(&u16::from(b':')) {
            return false;
        }
        let raiz = [w[0], w[1], u16::from(b'\\'), 0];
        // SAFETY: raiz terminada em zero.
        unsafe { GetDriveTypeW(raiz.as_ptr()) == DRIVE_FIXED }
    }

    /// SID em texto. `sid` precisa ser válido.
    unsafe fn sid_string(sid: PSID) -> io::Result<String> {
        let mut s: *mut u16 = std::ptr::null_mut();
        // SAFETY: SID válido pelo chamador; a string é liberada abaixo.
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

    /// Dono e entradas da DACL (`None` = DACL nula).
    pub fn security(p: &Path) -> io::Result<(String, Option<Vec<Entry>>)> {
        let w = wide(p);
        // SAFETY: caminho terminado em zero; o descritor é liberado no fim e os
        // ponteiros de dono e ACL apontam para dentro dele até lá.
        unsafe {
            let mut owner: PSID = std::ptr::null_mut();
            let mut dacl: *mut ACL = std::ptr::null_mut();
            let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
            let st = GetNamedSecurityInfoW(
                w.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                &mut owner,
                std::ptr::null_mut(),
                &mut dacl,
                std::ptr::null_mut(),
                &mut sd,
            );
            if st != ERROR_SUCCESS {
                return Err(io::Error::from_raw_os_error(st as i32));
            }
            let result = (|| {
                let owner = sid_string(owner)?;
                if dacl.is_null() {
                    return Ok((owner, None));
                }
                let mut entries = Vec::new();
                for i in 0..u32::from((*dacl).AceCount) {
                    let mut ace: *mut core::ffi::c_void = std::ptr::null_mut();
                    if GetAce(dacl, i, &mut ace) == 0 {
                        return Err(io::Error::last_os_error());
                    }
                    let h = &*(ace as *const ACE_HEADER);
                    let e = match h.AceType {
                        0 => {
                            // ACCESS_ALLOWED_ACE: máscara e SID logo depois do cabeçalho.
                            let a = &*(ace as *const ACCESS_ALLOWED_ACE);
                            let sid = sid_string(&a.SidStart as *const u32 as PSID)?;
                            let mask = a.Mask;
                            if h.AceFlags & INHERIT_ONLY_ACE != 0 {
                                Entry::InheritOnly { sid, mask }
                            } else {
                                Entry::Allow { sid, mask }
                            }
                        }
                        1 => Entry::Deny,
                        _ if h.AceFlags & INHERIT_ONLY_ACE != 0 => Entry::Deny,
                        _ => Entry::Unknown,
                    };
                    entries.push(e);
                }
                Ok((owner, Some(entries)))
            })();
            LocalFree(sd as *mut _);
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USER: &str = "S-1-5-21-1-2-3-1001";
    const USERS: &str = "S-1-5-32-545";

    fn allow(sid: &str, mask: u32) -> Entry {
        Entry::Allow {
            sid: sid.into(),
            mask,
        }
    }

    /// A raiz de uma unidade de dados, como o Windows a formata: Usuários
    /// autenticados com Modificar (0x1301BF), que inclui apagar a si mesma mas
    /// não apagar filhos.
    #[test]
    fn data_volume_root_is_fine_only_as_a_root() {
        const MODIFY: u32 = 0x0013_01BF;
        const FULL: u32 = 0x001F_01FF;
        let p = Path::new(r"D:\");
        let admin = TRUSTED_SIDS[1];
        let root = [allow(admin, FULL), allow("S-1-5-11", MODIFY)];
        assert!(judge(p, Role::VolumeRoot, admin, Some(&root)).is_ok());
        assert!(judge(p, Role::Ancestor, admin, Some(&root)).is_err());
        assert!(judge(p, Role::Folder, admin, Some(&root)).is_err());
        // Quem pode apagar filhos troca a pasta do programa: recusado.
        let open = [allow("S-1-1-0", FULL)];
        assert!(judge(p, Role::VolumeRoot, admin, Some(&open)).is_err());
        assert!(judge(p, Role::VolumeRoot, admin, Some(&[allow("S-1-5-11", 0x40)])).is_err());
    }

    /// Conferência de verdade num auxiliar instalado (CI do instalador):
    /// `IDA_BROKER_INSTALADO` aponta o executável; `IDA_BROKER_RECUSA=1` inverte.
    #[cfg(windows)]
    #[test]
    #[ignore = "precisa de um auxiliar instalado"]
    fn installed_broker_is_trusted() {
        let exe = std::env::var("IDA_BROKER_INSTALADO").expect("IDA_BROKER_INSTALADO");
        let r = check_executable(Path::new(&exe));
        if std::env::var("IDA_BROKER_RECUSA").is_ok() {
            assert!(r.is_err(), "devia recusar {exe}");
        } else {
            r.unwrap_or_else(|e| panic!("recusou {exe}: {e}"));
        }
    }

    #[test]
    fn what_is_created_in_a_private_folder_must_be_private_too() {
        let p = Path::new("x");
        let herda = |sid: &str, mask| Entry::InheritOnly {
            sid: sid.into(),
            mask,
        };
        assert!(judge_inherited(p, &[herda("S-1-3-0", 0x1f01ff), herda(USERS, 0x1200a9)]).is_ok());
        assert!(judge_inherited(p, &[herda(USERS, RIGHT_ADD_FILE)]).is_err());
    }

    /// No Windows de verdade (CI, como administrador): a pasta do DISM serve e
    /// a `Windows\Temp` não.
    #[cfg(windows)]
    #[test]
    fn system_temp_is_private_and_windows_temp_is_not_ci_only() {
        if std::env::var_os("CI").is_none() || !crate::session::is_elevated() {
            eprintln!("pulado: só no CI, como administrador");
            return;
        }
        let win = std::env::var("SystemRoot").unwrap();
        let win = Path::new(&win);
        check_private_folder(&win.join("SystemTemp")).unwrap();
        assert!(check_private_folder(&win.join("Temp")).is_err());
    }

    #[test]
    fn typical_program_files_acl_is_trusted() {
        // Administradores e SYSTEM total; Usuários só leitura/execução (0x1200a9).
        let acl = [
            allow("S-1-5-32-544", 0x1f01ff),
            allow("S-1-5-18", 0x1f01ff),
            allow(USERS, 0x1200a9),
            Entry::InheritOnly {
                sid: USERS.into(),
                mask: 0x1f01ff,
            },
            Entry::Deny,
        ];
        for role in [Role::Executable, Role::Folder, Role::Ancestor] {
            judge(Path::new("x"), role, "S-1-5-32-544", Some(&acl)).unwrap();
        }
    }

    #[test]
    fn user_writable_or_owned_is_refused() {
        let p = Path::new("x");
        let acl = [allow("S-1-5-32-544", 0x1f01ff), allow(USER, 0x1301bf)]; // Modify
        assert!(matches!(
            judge(p, Role::Executable, "S-1-5-32-544", Some(&acl)),
            Err(TrustError::Writable { .. })
        ));
        // Criar arquivo na pasta do executável permite plantar DLL.
        let acl = [allow(USERS, RIGHT_ADD_FILE | 0x1200a9)];
        assert!(judge(p, Role::Folder, "S-1-5-18", Some(&acl)).is_err());
        // ...mas numa pasta acima, criar arquivos não troca o executável.
        judge(p, Role::Ancestor, "S-1-5-18", Some(&acl)).unwrap();
        // Apagar filhos numa pasta acima permite trocar a pasta do app.
        let acl = [allow(USERS, RIGHT_DELETE_CHILD)];
        assert!(judge(p, Role::Ancestor, "S-1-5-18", Some(&acl)).is_err());
        assert!(matches!(
            judge(p, Role::Executable, USER, Some(&[])),
            Err(TrustError::Owner { .. })
        ));
        assert!(matches!(
            judge(p, Role::Executable, "S-1-5-18", None),
            Err(TrustError::Unverifiable { .. })
        ));
        assert!(matches!(
            judge(p, Role::Executable, "S-1-5-18", Some(&[Entry::Unknown])),
            Err(TrustError::Unverifiable { .. })
        ));
    }
}
