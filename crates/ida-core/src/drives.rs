//! Unidades que a interface pode oferecer para análise.

use ida_scan::storage::MediaKind;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Drive {
    pub letter: char,
    pub label: String,
    pub filesystem: String,
    pub total: u64,
    pub free: u64,
    pub media: MediaKind,
    /// Unidade removível (pendrive, cartão).
    pub removable: bool,
}

impl Drive {
    /// Tipo de disco quando a unidade não está na lista.
    pub fn unknown_media() -> MediaKind {
        MediaKind::Unknown
    }
}

/// Unidades fixas e removíveis com sistema de arquivos montado. Unidades de
/// rede, CD e RAM ficam de fora.
#[cfg(windows)]
pub fn list() -> Vec<Drive> {
    use std::path::Path;
    use windows_sys::Win32::Storage::FileSystem::{
        GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
    };
    const DRIVE_REMOVABLE: u32 = 2;
    const DRIVE_FIXED: u32 = 3;
    // SAFETY: sem argumentos; devolve uma máscara de bits.
    let mask = unsafe { GetLogicalDrives() };
    let mut out = Vec::new();
    for i in 0..26u32 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = char::from(b'A' + i as u8);
        let root: Vec<u16> = format!("{letter}:\\").encode_utf16().chain([0]).collect();
        // SAFETY: caminho terminado em zero.
        let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
        if kind != DRIVE_FIXED && kind != DRIVE_REMOVABLE {
            continue;
        }
        let mut label = [0u16; 261];
        let mut fs = [0u16; 64];
        // SAFETY: buffers locais com os tamanhos informados.
        let ok = unsafe {
            GetVolumeInformationW(
                root.as_ptr(),
                label.as_mut_ptr(),
                label.len() as u32,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                fs.as_mut_ptr(),
                fs.len() as u32,
            )
        };
        if ok == 0 {
            continue; // sem mídia (leitor de cartão vazio)
        }
        let text = |b: &[u16]| {
            let n = b.iter().position(|&c| c == 0).unwrap_or(b.len());
            String::from_utf16_lossy(&b[..n])
        };
        let path = format!("{letter}:\\");
        let (total, free) = ida_scan::space::volume_space(Path::new(&path)).unwrap_or((0, 0));
        out.push(Drive {
            letter,
            label: text(&label),
            filesystem: text(&fs),
            total,
            free,
            media: ida_scan::storage::media_kind(Path::new(&path)),
            removable: kind == DRIVE_REMOVABLE,
        });
    }
    out
}

#[cfg(not(windows))]
pub fn list() -> Vec<Drive> {
    Vec::new()
}

/// A unidade existe e é fixa ou removível? Consulta leve: não pergunta o
/// tipo do disco nem o espaço (um HD em repouso demoraria a responder).
#[cfg(windows)]
pub fn available(letter: char) -> bool {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    let l = letter.to_ascii_uppercase();
    if !l.is_ascii_uppercase() {
        return false;
    }
    // SAFETY: sem argumentos; devolve uma máscara de bits.
    let mask = unsafe { GetLogicalDrives() };
    if mask & (1 << (l as u32 - 'A' as u32)) == 0 {
        return false;
    }
    let root: Vec<u16> = format!("{l}:\\").encode_utf16().chain([0]).collect();
    // SAFETY: caminho terminado em zero.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    kind == 2 || kind == 3 // removível ou fixa
}

#[cfg(not(windows))]
pub fn available(_letter: char) -> bool {
    false
}

/// Espaço (total, livre) de uma unidade, sem as outras consultas de `list`.
#[cfg(windows)]
pub fn space(letter: char) -> Option<(u64, u64)> {
    let path = format!("{}:\\", letter.to_ascii_uppercase());
    ida_scan::space::volume_space(std::path::Path::new(&path))
}

#[cfg(not(windows))]
pub fn space(_letter: char) -> Option<(u64, u64)> {
    None
}

#[cfg(all(test, windows))]
mod tests {
    #[test]
    fn system_drive_is_listed() {
        let sys = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
        let letter = sys.chars().next().unwrap();
        let d = super::list();
        let c = d
            .iter()
            .find(|d| d.letter == letter)
            .expect("unidade do sistema");
        assert!(c.total > 0 && c.free <= c.total);
        assert!(!c.filesystem.is_empty());
        assert!(super::available(letter) && !super::available('?'));
        assert!(super::space(letter).is_some_and(|(t, f)| t > 0 && f <= t));
    }
}
