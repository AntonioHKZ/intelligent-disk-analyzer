//! Backend de enumeração do Windows, sem privilégios.
//!
//! Usa `GetFileInformationByHandleEx(FileIdExtdDirectoryInfo)`, que devolve em
//! lote, por diretório, o tamanho lógico, o alocado, os atributos e o ID de
//! 128 bits do arquivo, sem abrir cada arquivo. Sistemas de arquivos sem essa
//! classe usam `FileIdBothDirectoryInfo` (ID de 64 bits) e, por fim, `std::fs`. Pastas são abertas só com
//! `FILE_LIST_DIRECTORY` e sem seguir pontos de reanálise.

use std::ffi::c_void;
use std::io;
use std::mem::offset_of;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::atomic::{AtomicU8, Ordering};

use ida_index::{flags, Index};
use ida_ntfs::attr;
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER,
    ERROR_NOT_SUPPORTED, ERROR_NO_MORE_FILES, HANDLE, INVALID_HANDLE_VALUE,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FileIdBothDirectoryInfo, FileIdBothDirectoryRestartInfo, FileIdExtdDirectoryInfo,
    FileIdExtdDirectoryRestartInfo, GetFileInformationByHandleEx, GetVolumeInformationW,
    GetVolumePathNameW, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
    FILE_ID_BOTH_DIR_INFO, FILE_ID_EXTD_DIR_INFO, FILE_INFO_BY_HANDLE_CLASS, FILE_LIST_DIRECTORY,
    FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};

use crate::{
    parallel_walk, root_display_name, DirItem, Listing, ScanControl, ScanCounters, ScanOptions,
};

pub(crate) struct Handle(pub HANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: o handle veio de CreateFileW válido e é fechado uma única vez.
        unsafe { CloseHandle(self.0) };
    }
}

/// Caminho UTF-16 terminado em zero, com prefixo `\\?\` para aceitar mais de 260 caracteres.
pub(crate) fn wide_extended(p: &Path) -> Vec<u16> {
    let raw: Vec<u16> = p.as_os_str().encode_wide().collect();
    let bs = u16::from(b'\\');
    let mut out: Vec<u16> = Vec::with_capacity(raw.len() + 9);
    let starts = |pre: &str| raw.starts_with(&pre.encode_utf16().collect::<Vec<_>>());
    if starts(r"\\?\") || starts(r"\\.\") {
        out.extend_from_slice(&raw);
    } else if starts(r"\\") {
        out.extend(r"\\?\UNC\".encode_utf16());
        out.extend_from_slice(&raw[2..]);
    } else if raw.len() >= 2 && raw[1] == u16::from(b':') {
        out.extend(r"\\?\".encode_utf16());
        out.extend(
            raw.iter()
                .map(|&c| if c == u16::from(b'/') { bs } else { c }),
        );
    } else {
        out.extend_from_slice(&raw);
    }
    out.push(0);
    out
}

fn open_dir(p: &Path) -> io::Result<Handle> {
    let w = wide_extended(p);
    // SAFETY: `w` termina em zero e vive durante a chamada; acesso somente leitura.
    let h = unsafe {
        CreateFileW(
            w.as_ptr(),
            FILE_LIST_DIRECTORY,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    Ok(Handle(h))
}

/// Nome do sistema de arquivos do volume que contém `p` (NTFS, ReFS, exFAT, FAT32...).
pub(crate) fn volume_fs(p: &Path) -> Option<String> {
    let w = wide_extended(p);
    let mut vol = [0u16; 512];
    let mut fs = [0u16; 64];
    // SAFETY: buffers locais com tamanhos informados corretamente.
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

pub(crate) fn flags_from_attributes(a: u32) -> u16 {
    let mut f = 0;
    if a & attr::DIRECTORY != 0 {
        f |= flags::DIR;
    }
    if a & attr::REPARSE_POINT != 0 {
        f |= flags::REPARSE;
    }
    if a & attr::HIDDEN != 0 {
        f |= flags::HIDDEN;
    }
    if a & attr::SYSTEM != 0 {
        f |= flags::SYSTEM;
    }
    if a & attr::SPARSE_FILE != 0 {
        f |= flags::SPARSE;
    }
    if a & attr::COMPRESSED != 0 {
        f |= flags::COMPRESSED;
    }
    if attr::is_cloud(a) {
        f |= flags::CLOUD;
    }
    f
}

/// Onde ficam os campos em cada classe de consulta de diretório.
struct Layout {
    first: FILE_INFO_BY_HANDLE_CLASS,
    next: FILE_INFO_BY_HANDLE_CLASS,
    next_entry: usize,
    write_time: usize,
    eof: usize,
    alloc: usize,
    attrs: usize,
    name_len: usize,
    name: usize,
    file_id: usize,
    /// 16 bytes (ID de 128 bits, ReFS) ou 8.
    file_id_len: usize,
}

/// `FileIdExtdDirectoryInfo`: ID de 128 bits (único também no ReFS).
const EXTD: Layout = Layout {
    first: FileIdExtdDirectoryRestartInfo,
    next: FileIdExtdDirectoryInfo,
    next_entry: offset_of!(FILE_ID_EXTD_DIR_INFO, NextEntryOffset),
    write_time: offset_of!(FILE_ID_EXTD_DIR_INFO, LastWriteTime),
    eof: offset_of!(FILE_ID_EXTD_DIR_INFO, EndOfFile),
    alloc: offset_of!(FILE_ID_EXTD_DIR_INFO, AllocationSize),
    attrs: offset_of!(FILE_ID_EXTD_DIR_INFO, FileAttributes),
    name_len: offset_of!(FILE_ID_EXTD_DIR_INFO, FileNameLength),
    name: offset_of!(FILE_ID_EXTD_DIR_INFO, FileName),
    file_id: offset_of!(FILE_ID_EXTD_DIR_INFO, FileId),
    file_id_len: 16,
};

/// `FileIdBothDirectoryInfo`: ID de 64 bits, para sistemas sem a classe estendida.
const BOTH: Layout = Layout {
    first: FileIdBothDirectoryRestartInfo,
    next: FileIdBothDirectoryInfo,
    next_entry: offset_of!(FILE_ID_BOTH_DIR_INFO, NextEntryOffset),
    write_time: offset_of!(FILE_ID_BOTH_DIR_INFO, LastWriteTime),
    eof: offset_of!(FILE_ID_BOTH_DIR_INFO, EndOfFile),
    alloc: offset_of!(FILE_ID_BOTH_DIR_INFO, AllocationSize),
    attrs: offset_of!(FILE_ID_BOTH_DIR_INFO, FileAttributes),
    name_len: offset_of!(FILE_ID_BOTH_DIR_INFO, FileNameLength),
    name: offset_of!(FILE_ID_BOTH_DIR_INFO, FileName),
    file_id: offset_of!(FILE_ID_BOTH_DIR_INFO, FileId),
    file_id_len: 8,
};

/// Classe de consulta escolhida para a varredura: começa pela estendida e
/// desce uma vez por varredura se o sistema de arquivos não a suportar.
pub(crate) struct ClassChoice(AtomicU8);

const USE_EXTD: u8 = 0;
const USE_BOTH: u8 = 1;
// 2 em diante: `std::fs`.

fn unsupported(err: u32) -> bool {
    matches!(
        err,
        ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED | ERROR_INVALID_FUNCTION
    )
}

fn list(dir: &Path, choice: &ClassChoice) -> io::Result<Listing> {
    loop {
        let c = choice.0.load(Ordering::Relaxed);
        let layout = match c {
            USE_EXTD => &EXTD,
            USE_BOTH => &BOTH,
            _ => return crate::portable::list(dir, 0),
        };
        match list_with(dir, layout) {
            Err(e) if e.raw_os_error().is_some_and(|r| unsupported(r as u32)) => {
                // Sem essa classe neste sistema de arquivos: tenta a seguinte.
                let _ = choice
                    .0
                    .compare_exchange(c, c + 1, Ordering::Relaxed, Ordering::Relaxed);
            }
            r => return r,
        }
    }
}

fn list_with(dir: &Path, l: &Layout) -> io::Result<Listing> {
    let h = open_dir(dir)?;
    let mut buf = vec![0u64; 64 * 1024 / 8];
    let mut class = l.first;
    let mut items = Vec::new();
    let mut reparse_skipped = 0;
    loop {
        // SAFETY: buffer alinhado a 8 bytes, tamanho informado em bytes.
        let ok = unsafe {
            GetFileInformationByHandleEx(
                h.0,
                class,
                buf.as_mut_ptr() as *mut c_void,
                (buf.len() * 8) as u32,
            )
        };
        class = l.next;
        if ok == 0 {
            // SAFETY: leitura do último erro da thread.
            let err = unsafe { GetLastError() };
            if err == ERROR_NO_MORE_FILES {
                break;
            }
            return Err(io::Error::from_raw_os_error(err as i32));
        }
        // SAFETY: o sistema preencheu `buf` com registros da classe pedida,
        // encadeados; cada leitura abaixo é verificada contra o tamanho do buffer.
        let bytes = unsafe { std::slice::from_raw_parts(buf.as_ptr() as *const u8, buf.len() * 8) };
        let mut off = 0usize;
        loop {
            let rd32 = |o: usize| {
                bytes
                    .get(off + o..off + o + 4)
                    .map(|b| u32::from_le_bytes(b.try_into().unwrap()))
            };
            let rd64 = |o: usize| {
                bytes
                    .get(off + o..off + o + 8)
                    .map(|b| i64::from_le_bytes(b.try_into().unwrap()))
            };
            let next = rd32(l.next_entry).unwrap_or(0) as usize;
            let attrs = rd32(l.attrs).unwrap_or(0);
            let name_len = rd32(l.name_len).unwrap_or(0) as usize;
            let name_off = off + l.name;
            let Some(name_bytes) = bytes.get(name_off..name_off + name_len) else {
                break;
            };
            let units: Vec<u16> = name_bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            let is_dot = units == [u16::from(b'.')] || units == [u16::from(b'.'), u16::from(b'.')];
            if !is_dot {
                let (name, exact) = match String::from_utf16(&units) {
                    Ok(s) => (s, None),
                    Err(_) => (String::from_utf16_lossy(&units), Some(units)),
                };
                let mut f = flags_from_attributes(attrs);
                if exact.is_some() {
                    f |= flags::NAME_LOSSY;
                }
                let is_dir = f & flags::DIR != 0;
                let reparse = f & flags::REPARSE != 0;
                if reparse {
                    reparse_skipped += 1;
                }
                let eof = rd64(l.eof).unwrap_or(0).max(0) as u64;
                let alloc = rd64(l.alloc).unwrap_or(0).max(0) as u64;
                let fid = bytes
                    .get(off + l.file_id..off + l.file_id + l.file_id_len)
                    .map_or(0, |b| {
                        b.iter()
                            .rev()
                            .fold(0u128, |acc, &x| (acc << 8) | u128::from(x))
                    });
                let modified = rd64(l.write_time).unwrap_or(0).max(0) as u64;
                items.push(DirItem {
                    name,
                    exact,
                    flags: f,
                    logical: if is_dir { 0 } else { eof },
                    allocated: if is_dir { 0 } else { alloc },
                    // Sem contagem de links nesta consulta: todo arquivo informa seu ID.
                    file_id: (!is_dir && fid != 0).then_some(fid),
                    modified,
                    descend: is_dir && !reparse,
                });
            }
            if next == 0 {
                break;
            }
            off += next;
        }
    }
    Ok(Listing {
        items,
        reparse_skipped,
    })
}

pub fn scan(
    root: &Path,
    opts: &ScanOptions,
    ctl: &ScanControl,
) -> io::Result<(Index, ScanCounters, Option<String>)> {
    let fs = volume_fs(root);
    drop(open_dir(root)?);
    let choice = ClassChoice(AtomicU8::new(USE_EXTD));
    let (idx, c) = parallel_walk(root, root_display_name(root), opts, ctl, |d| {
        list(d, &choice)
    });
    Ok((idx, c, fs))
}
