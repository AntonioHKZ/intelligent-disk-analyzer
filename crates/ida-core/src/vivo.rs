//! Estado atual de um item no disco, para a simulação do plano (ADR 0015).
//! Só lê atributos: abre com `FILE_READ_ATTRIBUTES`, sem seguir junções
//! (`FILE_FLAG_OPEN_REPARSE_POINT`) e sem baixar da nuvem
//! (`FILE_FLAG_OPEN_NO_RECALL`). A Lixeira de cada unidade vem do Registro
//! do usuário (só leitura, como os provedores).

use crate::plano::{Bin, Live, Probe};

/// O disco de verdade.
#[derive(Default)]
pub struct Disco;

#[cfg(windows)]
mod imp {
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileAttributesW, GetFileInformationByHandle, GetFinalPathNameByHandleW,
        GetLongPathNameW, GetVolumeNameForVolumeMountPointW, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
        FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, INVALID_FILE_ATTRIBUTES,
        OPEN_EXISTING,
    };

    use crate::plano::{Bin, Live};

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn long(p: &str) -> String {
        if p.starts_with(r"\\") {
            p.to_owned()
        } else {
            format!(r"\\?\{p}")
        }
    }

    struct H(HANDLE);
    impl Drop for H {
        fn drop(&mut self) {
            // SAFETY: alça aberta por `live` e fechada uma vez.
            unsafe { CloseHandle(self.0) };
        }
    }

    pub fn live(path: &str) -> Result<Live, String> {
        // Pastas do caminho (sem o próprio item): nenhuma pode ser desvio.
        let parts: Vec<&str> = path.split('\\').filter(|s| !s.is_empty()).collect();
        let mut detour = None;
        for i in 2..parts.len() {
            let p = parts[..i].join("\\");
            let w = wide(&long(&p));
            // SAFETY: caminho terminado em zero.
            let a = unsafe { GetFileAttributesW(w.as_ptr()) };
            if a == INVALID_FILE_ATTRIBUTES {
                return Err(format!("{p} não existe mais"));
            }
            if a & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                detour = Some(p);
                break;
            }
        }
        let w = wide(&long(path));
        // SAFETY: só leitura de atributos; não segue links, não baixa da nuvem.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS
                    | FILE_FLAG_OPEN_REPARSE_POINT
                    | FILE_FLAG_OPEN_NO_RECALL,
                null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let h = H(h);
        // SAFETY: estrutura zerada é uma saída válida.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: alça válida.
        if unsafe { GetFileInformationByHandle(h.0, &mut info) } == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let mut buf = vec![0u16; 1024];
        let n = loop {
            // SAFETY: buffer do tamanho informado.
            let n = unsafe { GetFinalPathNameByHandleW(h.0, buf.as_mut_ptr(), buf.len() as u32, 0) }
                as usize;
            if n == 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            if n < buf.len() {
                break n;
            }
            buf.resize(n + 1, 0);
        };
        let final_path = String::from_utf16_lossy(&buf[..n])
            .trim_start_matches(r"\\?\")
            .to_owned();
        // O caminho pedido com nomes longos (expande 8.3; não segue junções).
        let mut lb = vec![0u16; 1024];
        // SAFETY: caminho terminado em zero e buffer do tamanho informado.
        let ln = unsafe { GetLongPathNameW(w.as_ptr(), lb.as_mut_ptr(), lb.len() as u32) } as usize;
        let long_path = if ln > 0 && ln < lb.len() {
            String::from_utf16_lossy(&lb[..ln])
                .trim_start_matches(r"\\?\")
                .to_owned()
        } else {
            String::new()
        };
        let ft = |hi: u32, lo: u32| (hi as u64) << 32 | lo as u64;
        Ok(Live {
            dir: info.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
            size: ft(info.nFileSizeHigh, info.nFileSizeLow),
            modified: ft(
                info.ftLastWriteTime.dwHighDateTime,
                info.ftLastWriteTime.dwLowDateTime,
            ),
            attrs: info.dwFileAttributes,
            links: info.nNumberOfLinks,
            file_id: file_id(h.0, &info),
            final_path,
            long_path,
            detour,
        })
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

    pub fn bin(drive: char) -> Bin {
        use ida_identify::{Hive, Sources, View};
        let root = wide(&format!("{drive}:\\"));
        let mut buf = [0u16; 64];
        // SAFETY: buffer de 64 posições (o nome do volume tem 49 + zero).
        let ok = unsafe {
            GetVolumeNameForVolumeMountPointW(root.as_ptr(), buf.as_mut_ptr(), buf.len() as u32)
        };
        if ok == 0 {
            return Bin::default();
        }
        let nome = String::from_utf16_lossy(&buf[..buf.iter().position(|&c| c == 0).unwrap_or(0)]);
        let Some(guid) = nome
            .find('{')
            .map(|i| nome[i..].trim_end_matches('\\').to_owned())
        else {
            return Bin::default();
        };
        let key =
            format!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\BitBucket\Volume\{guid}");
        let src = ida_identify::System;
        let get = |v: &str| {
            src.reg_u32(Hive::CurrentUser, View::Native, &key, v)
                .ok()
                .flatten()
        };
        Bin {
            nuke: get("NukeOnDelete") == Some(1),
            max_bytes: get("MaxCapacity").map(|mb| mb as u64 * 1024 * 1024),
        }
    }
}

#[cfg(windows)]
impl Probe for Disco {
    fn live(&self, path: &str) -> Result<Live, String> {
        imp::live(path)
    }
    fn bin(&self, drive: char) -> Bin {
        imp::bin(drive)
    }
}

#[cfg(not(windows))]
impl Probe for Disco {
    fn live(&self, _path: &str) -> Result<Live, String> {
        Err("só no Windows".into())
    }
    fn bin(&self, _drive: char) -> Bin {
        Bin::default()
    }
}
