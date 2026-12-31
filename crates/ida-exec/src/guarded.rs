//! O único lugar do executor que altera o disco (ADR 0003 e 0015): move um
//! item para a Lixeira com `SHFileOperationW` e `FOF_ALLOWUNDO`, depois de
//! travar as pastas do caminho e conferir o item de novo.

use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_SHARING_VIOLATION,
    HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, GetFileAttributesW, GetFileInformationByHandle, GetFinalPathNameByHandleW,
    GetLongPathNameW, GetVolumeNameForVolumeMountPointW, BY_HANDLE_FILE_INFORMATION, DELETE,
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    INVALID_FILE_ATTRIBUTES, OPEN_EXISTING,
};
use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows_sys::Win32::UI::Shell::{
    SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT,
    FOF_WANTNUKEWARNING, FO_DELETE, SHFILEOPSTRUCTW,
};

use crate::{Expect, Skip};

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

struct H(HANDLE);
impl Drop for H {
    fn drop(&mut self) {
        // SAFETY: alça aberta por `open` e fechada uma vez.
        unsafe { CloseHandle(self.0) };
    }
}

/// Abre sem seguir links nem baixar da nuvem.
fn open(path: &str, access: u32, share: u32) -> Result<H, u32> {
    let w = wide(&format!(r"\\?\{path}"));
    // SAFETY: caminho terminado em zero.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            access,
            share,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_OPEN_NO_RECALL,
            null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        // SAFETY: sem pré-condições.
        return Err(unsafe { GetLastError() });
    }
    Ok(H(h))
}

fn info(h: &H) -> Result<BY_HANDLE_FILE_INFORMATION, Skip> {
    // SAFETY: estrutura zerada é uma saída válida; alça válida.
    let mut i: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { GetFileInformationByHandle(h.0, &mut i) } == 0 {
        return Err(Skip::Failed(std::io::Error::last_os_error().to_string()));
    }
    Ok(i)
}

/// Identificador do item: o de 128 bits com o número de série do volume. O de
/// 64 bits (`nFileIndex`) não é garantido no ReFS; só é usado em FAT e exFAT,
/// que não têm o outro. `ida-core::vivo` e `ida-exec` calculam o mesmo valor.
fn file_id(h: HANDLE, i: &BY_HANDLE_FILE_INFORMATION) -> u128 {
    use windows_sys::Win32::Storage::FileSystem::{
        FileIdInfo, GetFileInformationByHandleEx, FILE_ID_INFO,
    };
    // SAFETY: estrutura zerada é uma saída válida, do tamanho informado.
    let mut f: FILE_ID_INFO = unsafe { std::mem::zeroed() };
    let ok = unsafe {
        GetFileInformationByHandleEx(
            h,
            FileIdInfo,
            (&mut f as *mut FILE_ID_INFO).cast(),
            std::mem::size_of::<FILE_ID_INFO>() as u32,
        )
    };
    if ok != 0 {
        return u128::from_le_bytes(f.FileId.Identifier) ^ (f.VolumeSerialNumber as u128) << 64;
    }
    (i.dwVolumeSerialNumber as u128) << 64
        | (i.nFileIndexHigh as u128) << 32
        | i.nFileIndexLow as u128
}

fn final_path(h: &H) -> Option<String> {
    let mut buf = vec![0u16; 1024];
    // SAFETY: buffer do tamanho informado.
    let n =
        unsafe { GetFinalPathNameByHandleW(h.0, buf.as_mut_ptr(), buf.len() as u32, 0) } as usize;
    (n > 0 && n < buf.len()).then(|| {
        String::from_utf16_lossy(&buf[..n])
            .trim_start_matches(r"\\?\")
            .to_owned()
    })
}

fn long_path(path: &str) -> Option<String> {
    let w = wide(&format!(r"\\?\{path}"));
    let mut buf = vec![0u16; 1024];
    // SAFETY: caminho terminado em zero e buffer do tamanho informado.
    let n = unsafe { GetLongPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| {
        String::from_utf16_lossy(&buf[..n])
            .trim_start_matches(r"\\?\")
            .to_owned()
    })
}

fn same(a: &str, b: &str) -> bool {
    a.trim_end_matches('\\').to_lowercase() == b.trim_end_matches('\\').to_lowercase()
}

/// Lixeira da unidade: `NukeOnDelete` e `MaxCapacity` (MB) do Registro do usuário.
fn bin(drive: char) -> (bool, Option<u64>) {
    let root = wide(&format!("{drive}:\\"));
    let mut buf = [0u16; 64];
    // SAFETY: buffer de 64 posições.
    if unsafe {
        GetVolumeNameForVolumeMountPointW(root.as_ptr(), buf.as_mut_ptr(), buf.len() as u32)
    } == 0
    {
        return (false, None);
    }
    let nome = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
    let Some(guid) = nome
        .find('{')
        .map(|i| nome[i..].trim_end_matches('\\').to_owned())
    else {
        return (false, None);
    };
    let key = wide(&format!(
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}"
    ));
    let get = |v: &str| {
        let v = wide(v);
        let mut data = 0u32;
        let mut size = 4u32;
        // SAFETY: leitura de um DWORD; saída de 4 bytes.
        let st = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                v.as_ptr(),
                RRF_RT_REG_DWORD,
                null_mut(),
                (&mut data as *mut u32).cast(),
                &mut size,
            )
        };
        (st == 0).then_some(data)
    };
    (
        get("NukeOnDelete") == Some(1),
        get("MaxCapacity").map(|mb| mb as u64 * 1024 * 1024),
    )
}

/// O que o executor conferiria agora (só leitura; para testes e diagnóstico).
pub fn identity(path: &str, total: u64) -> Result<Expect, Skip> {
    let h = open(
        path,
        FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
    )
    .map_err(|e| match e {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Skip::NotFound,
        _ => Skip::Failed(std::io::Error::from_raw_os_error(e as i32).to_string()),
    })?;
    let i = info(&h)?;
    Ok(Expect {
        dir: i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
        file_id: file_id(h.0, &i),
        size: (i.nFileSizeHigh as u64) << 32 | i.nFileSizeLow as u64,
        modified: (i.ftLastWriteTime.dwHighDateTime as u64) << 32
            | i.ftLastWriteTime.dwLowDateTime as u64,
        total,
    })
}

pub fn recycle(path: &str, expect: &Expect) -> Result<(), Skip> {
    // 1. Trava as pastas do caminho: ninguém as renomeia, apaga ou troca por
    // uma junção até o fim da operação.
    let travas = lock_parents(path)?;

    // 2. O item: aberto com acesso de exclusão (falha se outro programa o usa
    // sem permitir exclusão) e mantido aberto durante a operação.
    let item = open(
        path,
        FILE_READ_ATTRIBUTES | DELETE,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
    )
    .map_err(|e| match e {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Skip::NotFound,
        ERROR_SHARING_VIOLATION => Skip::InUse("outro programa está com o item aberto".into()),
        _ => Skip::Failed(std::io::Error::from_raw_os_error(e as i32).to_string()),
    })?;
    let i = info(&item)?;
    let a = i.dwFileAttributes;
    if a & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(Skip::Detour("o próprio item é uma junção ou link".into()));
    }
    if a & (FILE_ATTRIBUTE_OFFLINE
        | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
        | FILE_ATTRIBUTE_RECALL_ON_OPEN)
        != 0
    {
        return Err(Skip::Cloud);
    }
    let dir = a & FILE_ATTRIBUTE_DIRECTORY != 0;
    let id = file_id(item.0, &i);
    let size = (i.nFileSizeHigh as u64) << 32 | i.nFileSizeLow as u64;
    let modified =
        (i.ftLastWriteTime.dwHighDateTime as u64) << 32 | i.ftLastWriteTime.dwLowDateTime as u64;
    if dir != expect.dir {
        return Err(Skip::Changed("mudou de tipo (pasta ↔ arquivo)".into()));
    }
    if id != expect.file_id {
        return Err(Skip::Changed("é outro item com o mesmo nome".into()));
    }
    if !dir && (size != expect.size || modified != expect.modified) {
        return Err(Skip::Changed("tamanho ou data diferentes".into()));
    }
    match final_path(&item) {
        Some(f) if same(&f, path) || long_path(path).is_some_and(|l| same(&f, &l)) => {
            // O nome curto (PROGRA~1) passa na conferência do texto: vale o longo.
            crate::check_path(&f)?;
            crate::not_the_program(&f)?;
        }
        Some(f) => return Err(Skip::Detour(format!("o Windows abriu outro lugar: {f}"))),
        None => {
            return Err(Skip::Failed(
                "não foi possível conferir o caminho final".into(),
            ))
        }
    }

    // 3. A Lixeira precisa guardar o item; senão o Windows apagaria de vez.
    let (nuke, cap) = bin(path.as_bytes()[0].to_ascii_uppercase() as char);
    if nuke {
        return Err(Skip::Bin("configurada para remover na hora".into()));
    }
    if cap.is_some_and(|c| expect.total > c) {
        return Err(Skip::Bin(
            "o item é maior que a capacidade da Lixeira desta unidade".into(),
        ));
    }

    // 4. A operação: mover para a Lixeira, sem perguntar, mas com o aviso do
    // Windows antes de qualquer exclusão definitiva (última barreira).
    let from: Vec<u16> = path.encode_utf16().chain([0, 0]).collect();
    let mut op = SHFILEOPSTRUCTW {
        hwnd: null_mut(),
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        pTo: null(),
        fFlags: (FOF_ALLOWUNDO
            | FOF_NOCONFIRMATION
            | FOF_NOERRORUI
            | FOF_SILENT
            | FOF_WANTNUKEWARNING) as u16,
        fAnyOperationsAborted: 0,
        hNameMappings: null_mut(),
        lpszProgressTitle: null(),
    };
    // SAFETY: lista de um caminho terminada em dois zeros; estrutura preenchida.
    let st = unsafe { SHFileOperationW(&mut op) };
    drop(item);
    drop(travas);
    if st != 0 {
        return Err(Skip::Failed(format!("código {st:#x}")));
    }
    if op.fAnyOperationsAborted != 0 {
        return Err(Skip::Failed("cancelado".into()));
    }
    let w = wide(&format!(r"\\?\{path}"));
    // SAFETY: caminho terminado em zero.
    if unsafe { GetFileAttributesW(w.as_ptr()) } != INVALID_FILE_ATTRIBUTES {
        return Err(Skip::Failed("o item continua no lugar".into()));
    }
    Ok(())
}

// ---------------------------------------------------------------- Lixeira

fn bin_query(drive: char) -> Option<(u64, u64)> {
    use windows_sys::Win32::UI::Shell::{SHQueryRecycleBinW, SHQUERYRBINFO};
    let root = wide(&format!("{drive}:\\"));
    let mut info = SHQUERYRBINFO {
        cbSize: std::mem::size_of::<SHQUERYRBINFO>() as u32,
        i64Size: 0,
        i64NumItems: 0,
    };
    // SAFETY: estrutura com o tamanho preenchido; caminho terminado em zero.
    let st = unsafe { SHQueryRecycleBinW(root.as_ptr(), &mut info) };
    (st == 0).then_some((info.i64Size.max(0) as u64, info.i64NumItems.max(0) as u64))
}

pub fn recycle_bin(drive: char) -> Option<(u64, u64)> {
    bin_query(drive)
}

pub fn empty_recycle_bin(drive: char) -> Result<u64, Skip> {
    use windows_sys::Win32::UI::Shell::{
        SHEmptyRecycleBinW, SHERB_NOCONFIRMATION, SHERB_NOPROGRESSUI, SHERB_NOSOUND,
    };
    let antes = bin_query(drive)
        .ok_or_else(|| Skip::Failed("Lixeira indisponível nesta unidade".into()))?;
    if antes.1 == 0 {
        return Ok(0);
    }
    let root = wide(&format!("{drive}:\\"));
    // SAFETY: caminho da raiz terminado em zero; sem janela.
    let st = unsafe {
        SHEmptyRecycleBinW(
            null_mut(),
            root.as_ptr(),
            SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND,
        )
    };
    let depois = bin_query(drive).unwrap_or((0, 0));
    if st != 0 && depois.1 == antes.1 {
        return Err(Skip::Failed(format!("código {st:#x}")));
    }
    Ok(antes.0.saturating_sub(depois.0))
}

// ---------------------------------------------------------------- DISM

pub fn is_elevated() -> bool {
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    let mut token: HANDLE = null_mut();
    // SAFETY: pseudo-alça do processo atual; saída da alça do token.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return false;
    }
    let token = H(token);
    let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
    let mut len = 0u32;
    // SAFETY: estrutura do tamanho informado.
    let ok = unsafe {
        GetTokenInformation(
            token.0,
            TokenElevation,
            (&mut e as *mut TOKEN_ELEVATION).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        )
    };
    ok != 0 && e.TokenIsElevated != 0
}

fn system_dir() -> Option<String> {
    use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
    let mut buf = [0u16; 512];
    // SAFETY: buffer do tamanho informado.
    let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
    (n > 0 && n < buf.len()).then(|| String::from_utf16_lossy(&buf[..n]))
}

/// Antes do Windows 11 24H2, o DISM copia o `DismHost.exe` para a pasta
/// temporária e o executa elevado de lá (medido no CI em 16/12/2026; o 24H2 usa
/// a `System32`). A subpasta dele é fechada, mas a de cima seria a do usuário,
/// que poderia trocá-la: usa a `SystemTemp`, que só administradores alteram, e
/// não herda nenhuma variável de ambiente do usuário.
fn dism(sys: &str, acao: &str) -> Result<std::process::Command, Skip> {
    let win = sys.rsplit_once('\\').map_or(sys, |(w, _)| w);
    let temp = format!(r"{win}\SystemTemp");
    if !std::path::Path::new(&temp).is_dir() {
        return Err(Skip::Refused(
            "este Windows não tem a pasta temporária protegida que o DISM exige; use a Limpeza de Disco".into(),
        ));
    }
    let mut c = std::process::Command::new(format!(r"{sys}\Dism.exe"));
    c.args(["/Online", "/Cleanup-Image", acao, "/NoRestart"])
        .env_clear()
        .env("SystemRoot", win)
        .env("windir", win)
        .env("SystemDrive", &win[..2])
        .env("PATH", format!("{sys};{win}"))
        .env("TEMP", &temp)
        .env("TMP", &temp);
    Ok(c)
}

pub fn clean_component_store() -> Result<crate::DismOutcome, Skip> {
    if !is_elevated() {
        return Err(Skip::NeedsAdmin);
    }
    let sys = system_dir().ok_or_else(|| Skip::Failed("pasta de sistema desconhecida".into()))?;
    let out = dism(&sys, "/StartComponentCleanup")?
        .output()
        .map_err(|e| Skip::Failed(format!("Dism.exe: {e}")))?;
    match out.status.code() {
        Some(0) => Ok(crate::DismOutcome { restart: false }),
        Some(3010) => Ok(crate::DismOutcome { restart: true }),
        Some(740) => Err(Skip::NeedsAdmin),
        c => {
            let texto = String::from_utf8_lossy(&out.stdout);
            let fim: Vec<&str> = texto
                .lines()
                .filter(|l| !l.trim().is_empty())
                .rev()
                .take(2)
                .collect();
            Err(Skip::Failed(format!(
                "Dism.exe terminou com o código {}: {}",
                c.map_or("?".into(), |c| c.to_string()),
                fim.into_iter().rev().collect::<Vec<_>>().join(" ")
            )))
        }
    }
}

// ---------------------------------------------------------------- Cópia verificada (ADR 0016)

use std::sync::atomic::{AtomicBool, Ordering};

use crate::{Copied, CopyProgress};

/// Acesso pedido ao travar uma pasta. Ler a lista é essencial: o Windows só
/// aplica o compartilhamento a quem pede dados, e com `FILE_READ_ATTRIBUTES`
/// sozinho a pasta podia ser renomeada e apagada apesar da alça aberta.
const TRAVA: u32 = FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY;

/// Trava as pastas do caminho de `path` (sem o próprio item): abertas sem
/// compartilhar exclusão, e nenhuma pode ser junção ou link.
fn lock_parents(path: &str) -> Result<Vec<H>, Skip> {
    let parts: Vec<&str> = path.split('\\').collect();
    let mut travas = Vec::new();
    for i in 2..parts.len() {
        let p = parts[..i].join("\\");
        let h = open(&p, TRAVA, FILE_SHARE_READ | FILE_SHARE_WRITE).map_err(|e| match e {
            ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Skip::NotFound,
            ERROR_SHARING_VIOLATION => Skip::InUse(format!("a pasta {p} está sendo usada")),
            _ => Skip::Failed(format!(
                "{p}: {}",
                std::io::Error::from_raw_os_error(e as i32)
            )),
        })?;
        if info(&h)?.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(Skip::Detour(format!("{p} é uma junção ou link")));
        }
        travas.push(h);
    }
    Ok(travas)
}

const CLOUD: u32 =
    FILE_ATTRIBUTE_OFFLINE | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS | FILE_ATTRIBUTE_RECALL_ON_OPEN;

/// Um item da origem: caminho relativo a ela e o que a cópia precisa manter.
struct Item {
    rel: String,
    dir: bool,
    tamanho: u64,
    criado: u64,
    modificado: u64,
    atributos: u32,
}

/// O que existe dentro da origem, em ordem de caminho.
fn listar(raiz: &str) -> Result<Vec<Item>, Skip> {
    use std::os::windows::fs::MetadataExt;
    let mut out = Vec::new();
    let mut pilha = vec![String::new()];
    while let Some(rel) = pilha.pop() {
        let abs = if rel.is_empty() {
            raiz.to_owned()
        } else {
            format!("{raiz}\\{rel}")
        };
        let rd = std::fs::read_dir(format!(r"\\?\{abs}"))
            .map_err(|e| Skip::Failed(format!("{abs}: {e}")))?;
        for e in rd {
            let e = e.map_err(|e| Skip::Failed(e.to_string()))?;
            let nome = e.file_name().to_string_lossy().into_owned();
            let r = if rel.is_empty() {
                nome
            } else {
                format!("{rel}\\{nome}")
            };
            let m = std::fs::symlink_metadata(e.path()).map_err(|e| Skip::Failed(e.to_string()))?;
            let a = m.file_attributes();
            if a & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(Skip::Detour(format!(
                    "contém uma junção ou link: {raiz}\\{r}"
                )));
            }
            if a & CLOUD != 0 {
                return Err(Skip::Cloud);
            }
            let dir = a & FILE_ATTRIBUTE_DIRECTORY != 0;
            out.push(Item {
                rel: r.clone(),
                dir,
                tamanho: if dir { 0 } else { m.len() },
                criado: m.creation_time(),
                modificado: m.last_write_time(),
                atributos: a,
            });
            if dir {
                pilha.push(r);
            }
        }
    }
    out.sort_by(|a, b| a.rel.cmp(&b.rel));
    Ok(out)
}

/// Dá a `path` (criado por esta cópia) as datas e os atributos da origem:
/// somente leitura, oculto, sistema, arquivamento e fora da indexação.
fn manter_datas(path: &str, criado: u64, modificado: u64, atributos: u32) -> Result<(), Skip> {
    use windows_sys::Win32::Storage::FileSystem::{
        FileBasicInfo, SetFileInformationByHandle, FILE_ATTRIBUTE_ARCHIVE, FILE_ATTRIBUTE_HIDDEN,
        FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_NOT_CONTENT_INDEXED, FILE_ATTRIBUTE_READONLY,
        FILE_ATTRIBUTE_SYSTEM, FILE_BASIC_INFO, FILE_WRITE_ATTRIBUTES,
    };
    let manter = atributos
        & (FILE_ATTRIBUTE_READONLY
            | FILE_ATTRIBUTE_HIDDEN
            | FILE_ATTRIBUTE_SYSTEM
            | FILE_ATTRIBUTE_ARCHIVE
            | FILE_ATTRIBUTE_NOT_CONTENT_INDEXED);
    let falha = |e: std::io::Error| Skip::Failed(format!("datas e atributos de {path}: {e}"));
    let h = open(
        path,
        FILE_WRITE_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
    )
    .map_err(|e| falha(std::io::Error::from_raw_os_error(e as i32)))?;
    // Zero nas outras datas quer dizer "não mexer".
    let i = FILE_BASIC_INFO {
        CreationTime: criado as i64,
        LastAccessTime: 0,
        LastWriteTime: modificado as i64,
        ChangeTime: 0,
        FileAttributes: if manter == 0 {
            FILE_ATTRIBUTE_NORMAL
        } else {
            manter
        },
    };
    // SAFETY: alça válida; estrutura do tamanho informado.
    let ok = unsafe {
        SetFileInformationByHandle(
            h.0,
            FileBasicInfo,
            (&i as *const FILE_BASIC_INFO).cast(),
            std::mem::size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    if ok == 0 {
        return Err(falha(std::io::Error::last_os_error()));
    }
    Ok(())
}

fn criar_pasta(path: &str) -> Result<(), Skip> {
    use windows_sys::Win32::Storage::FileSystem::CreateDirectoryW;
    let w = wide(&format!(r"\\?\{path}"));
    // SAFETY: caminho terminado em zero; sem descritor de segurança (herda).
    if unsafe { CreateDirectoryW(w.as_ptr(), null()) } == 0 {
        return Err(Skip::Failed(format!(
            "{path}: {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

/// Desfaz o que a cópia criou, do mais fundo para o mais raso. Falso se algo
/// não pôde ser apagado (a unidade foi desconectada, por exemplo).
fn desfazer(criados: &[(String, bool)]) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{
        DeleteFileW, RemoveDirectoryW, SetFileAttributesW, FILE_ATTRIBUTE_NORMAL,
    };
    let mut tudo = true;
    for (p, dir) in criados.iter().rev() {
        let w = wide(&format!(r"\\?\{p}"));
        // SAFETY: caminhos que esta cópia criou, terminados em zero.
        tudo &= unsafe {
            // O Windows não apaga o que já ficou somente leitura.
            SetFileAttributesW(w.as_ptr(), FILE_ATTRIBUTE_NORMAL);
            if *dir {
                RemoveDirectoryW(w.as_ptr())
            } else {
                DeleteFileW(w.as_ptr())
            }
        } != 0;
    }
    tudo
}

struct Sha(windows_sys::Win32::Security::Cryptography::BCRYPT_HASH_HANDLE);
impl Sha {
    fn new() -> Result<Sha, Skip> {
        use windows_sys::Win32::Security::Cryptography::{
            BCryptCreateHash, BCRYPT_SHA256_ALG_HANDLE,
        };
        let mut h = null_mut();
        // SAFETY: pseudo-alça do SHA-256; objeto alocado pelo CNG.
        let st = unsafe {
            BCryptCreateHash(
                BCRYPT_SHA256_ALG_HANDLE,
                &mut h,
                null_mut(),
                0,
                null(),
                0,
                0,
            )
        };
        if st != 0 {
            return Err(Skip::Failed(format!("SHA-256: {st:#x}")));
        }
        Ok(Sha(h))
    }
    fn update(&mut self, d: &[u8]) -> Result<(), Skip> {
        use windows_sys::Win32::Security::Cryptography::BCryptHashData;
        // SAFETY: alça válida; o CNG só lê o buffer (blocos de até 1 MB).
        if unsafe { BCryptHashData(self.0, d.as_ptr(), d.len() as u32, 0) } != 0 {
            return Err(Skip::Failed("SHA-256".into()));
        }
        Ok(())
    }
    fn finish(self) -> Result<[u8; 32], Skip> {
        use windows_sys::Win32::Security::Cryptography::BCryptFinishHash;
        let mut out = [0u8; 32];
        // SAFETY: saída de 32 bytes.
        if unsafe { BCryptFinishHash(self.0, out.as_mut_ptr(), 32, 0) } != 0 {
            return Err(Skip::Failed("SHA-256".into()));
        }
        Ok(out)
    }
}
impl Drop for Sha {
    fn drop(&mut self) {
        use windows_sys::Win32::Security::Cryptography::BCryptDestroyHash;
        // SAFETY: alça criada por BCryptCreateHash.
        unsafe { BCryptDestroyHash(self.0) };
    }
}

fn ler(h: &H, buf: &mut [u8]) -> Result<usize, Skip> {
    use windows_sys::Win32::Storage::FileSystem::ReadFile;
    let mut n = 0u32;
    // SAFETY: buffer do tamanho informado; alça síncrona.
    if unsafe { ReadFile(h.0, buf.as_mut_ptr(), buf.len() as u32, &mut n, null_mut()) } == 0 {
        return Err(Skip::Failed(std::io::Error::last_os_error().to_string()));
    }
    Ok(n as usize)
}

const BLOCO: usize = 1024 * 1024;
/// Alinhamento da leitura sem cache: cobre setores de 512 bytes e de 4 KB.
const SETOR: usize = 4096;

/// SHA-256 do que está **no disco**, não no cache do Windows: com a leitura sem
/// cache, o que ainda não foi gravado é gravado antes e lido de volta. `area`
/// tem `BLOCO + SETOR` bytes.
fn resumo_do_disco(path: &str, area: &mut [u8], cancel: &AtomicBool) -> Result<[u8; 32], Skip> {
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_NO_BUFFERING;
    let h = abrir_leitura(path, FILE_FLAG_NO_BUFFERING)?;
    let inicio = area.as_ptr().align_offset(SETOR);
    resumo_de(&h, &mut area[inicio..inicio + BLOCO], cancel)
}

/// Abre para ler, sem baixar da nuvem. Enquanto a alça existir, ninguém altera,
/// apaga nem renomeia o arquivo.
fn abrir_leitura(path: &str, opcoes: u32) -> Result<H, Skip> {
    use windows_sys::Win32::Storage::FileSystem::{FILE_FLAG_SEQUENTIAL_SCAN, FILE_READ_DATA};
    let w = wide(&format!(r"\\?\{path}"));
    // SAFETY: só leitura; não baixa da nuvem.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            FILE_READ_DATA | windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE,
            FILE_SHARE_READ,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_SEQUENTIAL_SCAN | opcoes,
            null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(Skip::Failed(format!(
            "{path}: {}",
            std::io::Error::last_os_error()
        )));
    }
    Ok(H(h))
}

fn resumo_de(h: &H, buf: &mut [u8], cancel: &AtomicBool) -> Result<[u8; 32], Skip> {
    let mut sha = Sha::new()?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Skip::Failed("cancelado".into()));
        }
        let n = ler(h, buf)?;
        sha.update(&buf[..n])?;
        // Bloco incompleto é o fim do arquivo. Sem cache, ler de novo a partir
        // de uma posição desalinhada daria erro.
        if n < buf.len() {
            return sha.finish();
        }
    }
}

/// Copia um arquivo resumindo a origem no caminho; devolve o resumo da origem.
/// `para` só entra em `criados` depois de criado: se já havia um arquivo ali,
/// ele não é da cópia e não pode ser desfeito com ela.
fn copiar_arquivo(
    de: &str,
    para: &str,
    buf: &mut [u8],
    criados: &mut Vec<(String, bool)>,
    cancel: &AtomicBool,
    p: &CopyProgress,
) -> Result<[u8; 32], Skip> {
    use windows_sys::Win32::Foundation::GENERIC_WRITE;
    use windows_sys::Win32::Storage::FileSystem::{
        WriteFile, CREATE_NEW, FILE_ATTRIBUTE_NORMAL, FILE_FLAG_SEQUENTIAL_SCAN, FILE_READ_DATA,
    };
    let ws = wide(&format!(r"\\?\{de}"));
    // SAFETY: só leitura da origem; não baixa da nuvem; ninguém escreve nela enquanto isso.
    let src = unsafe {
        CreateFileW(
            ws.as_ptr(),
            FILE_READ_DATA | windows_sys::Win32::Storage::FileSystem::SYNCHRONIZE,
            FILE_SHARE_READ,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_SEQUENTIAL_SCAN,
            null_mut(),
        )
    };
    if src == INVALID_HANDLE_VALUE {
        return Err(Skip::InUse(format!(
            "{de}: {}",
            std::io::Error::last_os_error()
        )));
    }
    let src = H(src);
    let wd = wide(&format!(r"\\?\{para}"));
    // SAFETY: cria um arquivo novo (falha se já existir).
    let dst = unsafe {
        CreateFileW(
            wd.as_ptr(),
            GENERIC_WRITE,
            0,
            null(),
            CREATE_NEW,
            FILE_ATTRIBUTE_NORMAL,
            null_mut(),
        )
    };
    if dst == INVALID_HANDLE_VALUE {
        return Err(Skip::Failed(format!(
            "{para}: {}",
            std::io::Error::last_os_error()
        )));
    }
    let dst = H(dst);
    criados.push((para.to_owned(), false));
    let mut sha = Sha::new()?;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(Skip::Failed("cancelado".into()));
        }
        let n = ler(&src, buf)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n])?;
        let mut escrito = 0usize;
        while escrito < n {
            let mut w = 0u32;
            // SAFETY: fatia válida do buffer; alça de escrita do arquivo novo.
            if unsafe {
                WriteFile(
                    dst.0,
                    buf[escrito..n].as_ptr(),
                    (n - escrito) as u32,
                    &mut w,
                    null_mut(),
                )
            } == 0
                || w == 0
            {
                return Err(Skip::Failed(format!(
                    "{para}: {}",
                    std::io::Error::last_os_error()
                )));
            }
            escrito += w as usize;
        }
        p.done.fetch_add(n as u64, Ordering::Relaxed);
    }
    sha.finish()
}

fn free_and_fs(drive: char) -> Option<(u64, String)> {
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumeInformationW};
    let root = wide(&format!("{drive}:\\"));
    let mut livre = 0u64;
    // SAFETY: raiz terminada em zero; saída de 64 bits.
    if unsafe { GetDiskFreeSpaceExW(root.as_ptr(), &mut livre, null_mut(), null_mut()) } == 0 {
        return None;
    }
    let mut fs = [0u16; 32];
    // SAFETY: buffer do nome do sistema de arquivos com o tamanho informado.
    let ok = unsafe {
        GetVolumeInformationW(
            root.as_ptr(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            null_mut(),
            fs.as_mut_ptr(),
            fs.len() as u32,
        )
    };
    if ok == 0 {
        return None;
    }
    let n = fs.iter().position(|&c| c == 0).unwrap_or(0);
    Some((livre, String::from_utf16_lossy(&fs[..n])))
}

pub fn copy_verified(
    src: &str,
    dest: &str,
    expect: &Expect,
    cancel: &AtomicBool,
    p: &CopyProgress,
) -> Result<Copied, Skip> {
    // 1. A origem: pastas acima travadas, o mesmo item da revisão.
    let _travas = lock_parents(src)?;
    let item = open(
        src,
        FILE_READ_ATTRIBUTES,
        FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
    )
    .map_err(|e| match e {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Skip::NotFound,
        _ => Skip::Failed(std::io::Error::from_raw_os_error(e as i32).to_string()),
    })?;
    let i = info(&item)?;
    if i.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(Skip::Detour("o próprio item é uma junção ou link".into()));
    }
    let id = file_id(item.0, &i);
    if i.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0 || !expect.dir {
        return Err(Skip::Refused(
            "a cópia verificada é para pastas (jogos e programas portáteis)".into(),
        ));
    }
    if id != expect.file_id {
        return Err(Skip::Changed("é outra pasta com o mesmo nome".into()));
    }
    let itens = listar(src)?;
    let total: u64 = itens.iter().map(|x| x.tamanho).sum();
    p.total.store(total, Ordering::Relaxed);

    // 2. O destino: não existe, pasta-mãe sem desvio, NTFS, espaço com folga.
    let (mae, _) = dest
        .rsplit_once('\\')
        .ok_or_else(|| Skip::Refused("destino inválido".into()))?;
    let mut criados: Vec<(String, bool)> = Vec::new();
    let mut criou_mae = false;
    let w = wide(&format!(r"\\?\{mae}"));
    // SAFETY: caminho terminado em zero.
    if unsafe { GetFileAttributesW(w.as_ptr()) } == INVALID_FILE_ATTRIBUTES {
        // Só a pasta logo abaixo da raiz da unidade (ex.: D:\Jogos) pode ser criada.
        if mae.matches('\\').count() != 1 {
            return Err(Skip::Refused(format!("a pasta {mae} não existe")));
        }
        criar_pasta(mae)?;
        criou_mae = true;
    }
    // Ficam até o fim, inclusive ao desfazer: ninguém troca uma pasta acima do
    // destino por uma junção para a limpeza apagar em outro lugar.
    let travas_destino = lock_parents(dest);
    let resultado = (|| {
        if let Err(e) = &travas_destino {
            return Err(e.clone());
        }
        let wd = wide(&format!(r"\\?\{dest}"));
        // SAFETY: caminho terminado em zero.
        if unsafe { GetFileAttributesW(wd.as_ptr()) } != INVALID_FILE_ATTRIBUTES {
            return Err(Skip::Refused(format!("{dest} já existe")));
        }
        let letra = dest.as_bytes()[0] as char;
        let (livre, fs) = free_and_fs(letra)
            .ok_or_else(|| Skip::Failed("unidade de destino indisponível".into()))?;
        if !fs.eq_ignore_ascii_case("NTFS") {
            return Err(Skip::Refused(format!(
                "o destino é {fs}; jogos e programas precisam de NTFS"
            )));
        }
        if livre < total + total / 10 {
            return Err(Skip::Refused(
                "falta espaço no destino (com 10% de folga)".into(),
            ));
        }
        // 3. Copia, resumindo a origem no caminho; depois relê o destino e confere.
        criar_pasta(dest)?;
        criados.push((dest.to_owned(), true));
        // A pasta-mãe, se vazia, ainda podia virar uma junção entre a trava e
        // a criação: o destino precisa ter ficado onde foi pedido.
        let onde = open(
            dest,
            FILE_READ_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
        )
        .ok()
        .and_then(|h| final_path(&h));
        if !onde.is_some_and(|f| same(&f, dest) || long_path(dest).is_some_and(|l| same(&f, &l))) {
            return Err(Skip::Detour(format!("{dest} foi parar em outro lugar")));
        }
        let mut buf = vec![0u8; BLOCO + SETOR];
        let mut arquivos = 0u64;
        for Item { rel, dir, .. } in &itens {
            let de = format!("{src}\\{rel}");
            let para = format!("{dest}\\{rel}");
            if *dir {
                criar_pasta(&para)?;
                criados.push((para, true));
                continue;
            }
            let r1 = copiar_arquivo(&de, &para, &mut buf, &mut criados, cancel, p)?;
            let r2 = resumo_do_disco(&para, &mut buf, cancel)?;
            if r1 != r2 {
                return Err(Skip::Failed(format!(
                    "a cópia de {rel} não confere com a origem"
                )));
            }
            arquivos += 1;
            p.files.store(arquivos, Ordering::Relaxed);
        }
        // 4. Nada na origem pode ter mudado durante a cópia (um jogo aberto
        // salvando, por exemplo): a cópia conferida seria de uma versão velha,
        // e a origem nova iria para a Lixeira.
        let depois = listar(src)?;
        if depois.len() != itens.len() {
            return Err(Skip::Changed(
                "arquivos foram criados ou apagados na origem durante a cópia".into(),
            ));
        }
        let diferente = |a: &Item, b: &Item| {
            a.rel != b.rel
                || a.dir != b.dir
                || (!a.dir && (a.tamanho != b.tamanho || a.modificado != b.modificado))
        };
        if let Some((a, _)) = depois.iter().zip(&itens).find(|(a, b)| diferente(a, b)) {
            return Err(Skip::Changed(format!("{} mudou durante a cópia", a.rel)));
        }
        // 5. Datas e atributos, por último: criar um arquivo muda a data da pasta.
        for x in &itens {
            let para = format!("{dest}\\{}", x.rel);
            manter_datas(&para, x.criado, x.modificado, x.atributos)?;
        }
        let t = |a: windows_sys::Win32::Foundation::FILETIME| {
            (a.dwHighDateTime as u64) << 32 | a.dwLowDateTime as u64
        };
        manter_datas(
            dest,
            t(i.ftCreationTime),
            t(i.ftLastWriteTime),
            i.dwFileAttributes,
        )?;
        Ok(Copied {
            files: arquivos,
            bytes: total,
        })
    })();
    drop(item);
    let Err(erro) = resultado else {
        return resultado;
    };
    let limpo = desfazer(&criados);
    drop(travas_destino);
    if criou_mae {
        // Só sai se estiver vazia: outro programa pode já estar usando a pasta.
        desfazer(&[(mae.to_owned(), true)]);
    }
    if limpo {
        return Err(erro);
    }
    Err(Skip::Failed(format!(
        "{erro}. Pode ter sobrado uma cópia incompleta em {dest}; a origem não foi alterada"
    )))
}

/// Confere o instalador e o inicia com o pedido de administrador do Windows. A
/// alça fica aberta até ele iniciar: o arquivo conferido é o executado.
pub fn start_installer(path: &str, sha256: &[u8; 32]) -> Result<(), Skip> {
    use windows_sys::Win32::Foundation::ERROR_CANCELLED;
    use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SHELLEXECUTEINFOW};
    // Uma junção no caminho poderia ser trocada depois da conferência.
    let _travas = lock_parents(path)?;
    let h = abrir_leitura(path, 0)?;
    let mut buf = vec![0u8; BLOCO];
    if resumo_de(&h, &mut buf, &AtomicBool::new(false))? != *sha256 {
        return Err(Skip::Changed(
            "o instalador baixado não é o anunciado".into(),
        ));
    }
    let (verb, file) = (wide("runas"), wide(path));
    // /P: só a barra de progresso; /UPDATE: mantém atalhos e dados; /R: reabre o app.
    let args = wide("/P /UPDATE /R");
    // SAFETY: estrutura zerada com o tamanho preenchido; textos terminados em
    // zero e vivos durante a chamada; nenhuma alça é devolvida (fMask zero).
    let ok = unsafe {
        let mut i: SHELLEXECUTEINFOW = std::mem::zeroed();
        i.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        i.lpVerb = verb.as_ptr();
        i.lpFile = file.as_ptr();
        i.lpParameters = args.as_ptr();
        i.nShow = 1; // SW_SHOWNORMAL
        ShellExecuteExW(&mut i)
    };
    let e = std::io::Error::last_os_error();
    drop(h);
    match ok {
        0 if e.raw_os_error() == Some(ERROR_CANCELLED as i32) => Err(Skip::Refused(
            "a permissão de administrador não foi dada".into(),
        )),
        0 => Err(Skip::Failed(e.to_string())),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A trava precisa travar: sem `FILE_LIST_DIRECTORY` este teste falha.
    #[test]
    fn locked_parents_cannot_be_renamed_or_removed() {
        let t = std::fs::canonicalize(std::env::temp_dir()).unwrap();
        let t = t.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
        let base = format!(r"{t}\ida-trava-{}", std::process::id());
        let (mae, outra) = (format!(r"{base}\mae"), format!(r"{base}\outra"));
        std::fs::create_dir_all(&mae).unwrap();
        let travas = lock_parents(&format!(r"{mae}\item")).unwrap();
        assert!(std::fs::rename(&mae, &outra).is_err(), "renomeou");
        assert!(std::fs::remove_dir(&mae).is_err(), "apagou");
        assert!(std::path::Path::new(&mae).is_dir());
        drop(travas);
        std::fs::rename(&mae, &outra).unwrap();
        std::fs::remove_dir_all(&base).unwrap();
    }

    /// Só elevado (CI): com o ambiente limpo o DISM funciona, e o `DismHost`
    /// nunca roda da pasta temporária do usuário (no 24H2, de nenhuma).
    #[test]
    fn dism_runs_from_the_protected_temp_ci_only() {
        if std::env::var_os("CI").is_none() || !is_elevated() {
            eprintln!("pulado: só no CI, como administrador");
            return;
        }
        let sys = system_dir().unwrap();
        let temp = sys
            .replace("System32", "SystemTemp")
            .replace("system32", "SystemTemp");
        let hosts = |p: &std::path::Path| {
            std::fs::read_dir(p)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.path().join("DismHost.exe").exists())
                .count()
        };
        let mut filho = dism(&sys, "/CheckHealth")
            .unwrap()
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let (mut protegida, mut usuario) = (0, 0);
        let st = loop {
            protegida = protegida.max(hosts(std::path::Path::new(&temp)));
            usuario = usuario.max(hosts(&std::env::temp_dir()));
            if let Some(st) = filho.try_wait().unwrap() {
                break st;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        println!("DISM: {st}; DismHost na SystemTemp: {protegida}, na do usuário: {usuario}");
        assert!(st.success());
        assert_eq!(usuario, 0);
    }
}
