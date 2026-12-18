//! Tipo de mídia do volume e prioridade de E/S da varredura.
//!
//! - `media_kind`: SSD ou HD, pela penalidade de busca que o próprio driver de
//!   armazenamento informa (funciona sem administrador). Serve para adaptar a
//!   varredura ao disco e para explicar tempos ao usuário.
//! - `BackgroundIo`: põe a thread atual em modo de segundo plano do Windows
//!   (prioridade de CPU e de E/S muito baixas) enquanto existir, para que a
//!   análise não deixe o computador lento.

use std::path::Path;

/// Tipo de mídia do volume.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    /// Sem penalidade de busca (SSD, NVMe).
    Ssd,
    /// Com penalidade de busca (disco rígido).
    Hdd,
    /// O driver não informou (rede, alguns USB, fora do Windows).
    Unknown,
}

impl MediaKind {
    pub fn name(self) -> &'static str {
        match self {
            MediaKind::Ssd => "SSD",
            MediaKind::Hdd => "HD",
            MediaKind::Unknown => "desconhecido",
        }
    }
}

/// Tipo de mídia do volume que contém `p`.
pub fn media_kind(p: &Path) -> MediaKind {
    sys::media_kind(p)
}

/// Enquanto existir, a thread que o criou fica em modo de E/S de segundo
/// plano. Ao sair do escopo, a thread volta ao normal (a varredura da MFT roda
/// na thread de quem chama e não pode deixá-la rebaixada).
pub struct BackgroundIo {
    active: bool,
}

impl BackgroundIo {
    /// Entra em segundo plano se `enable`; caso contrário, não faz nada.
    pub fn enter(enable: bool) -> Self {
        BackgroundIo {
            active: enable && sys::background(true),
        }
    }

    pub fn is_active(&self) -> bool {
        self.active
    }
}

impl Drop for BackgroundIo {
    fn drop(&mut self) {
        if self.active {
            sys::background(false);
        }
    }
}

#[cfg(windows)]
mod sys {
    use std::path::Path;

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetVolumeNameForVolumeMountPointW, GetVolumePathNameW, FILE_SHARE_READ,
        FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Ioctl::{
        PropertyStandardQuery, StorageDeviceSeekPenaltyProperty, DEVICE_SEEK_PENALTY_DESCRIPTOR,
        IOCTL_STORAGE_QUERY_PROPERTY, STORAGE_PROPERTY_QUERY,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
        THREAD_MODE_BACKGROUND_END,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    use super::MediaKind;
    use crate::win_api::{wide_extended, Handle};

    /// `\\?\Volume{...}` (sem a barra final) do volume que contém `p`.
    fn volume_device(p: &Path) -> Option<Vec<u16>> {
        let w = wide_extended(p);
        let mut mount = [0u16; 512];
        let mut name = [0u16; 64];
        // SAFETY: buffers locais com os tamanhos informados.
        unsafe {
            if GetVolumePathNameW(w.as_ptr(), mount.as_mut_ptr(), mount.len() as u32) == 0 {
                return None;
            }
            if GetVolumeNameForVolumeMountPointW(
                mount.as_ptr(),
                name.as_mut_ptr(),
                name.len() as u32,
            ) == 0
            {
                return None;
            }
        }
        let mut n = name.iter().position(|&c| c == 0)?;
        if n > 0 && name[n - 1] == u16::from(b'\\') {
            n -= 1;
        }
        let mut v = name[..n].to_vec();
        v.push(0);
        Some(v)
    }

    pub fn media_kind(p: &Path) -> MediaKind {
        let Some(dev) = volume_device(p) else {
            return MediaKind::Unknown;
        };
        // SAFETY: nome terminado em zero; acesso 0 (só consultas ao dispositivo).
        let h = unsafe {
            CreateFileW(
                dev.as_ptr(),
                0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                std::ptr::null(),
                OPEN_EXISTING,
                0,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return MediaKind::Unknown;
        }
        let h = Handle(h);
        let q = STORAGE_PROPERTY_QUERY {
            PropertyId: StorageDeviceSeekPenaltyProperty,
            QueryType: PropertyStandardQuery,
            AdditionalParameters: [0],
        };
        // SAFETY: estruturas C simples, com os tamanhos informados; o sistema
        // escreve no máximo o tamanho da saída.
        let (ok, d) = unsafe {
            let mut d: DEVICE_SEEK_PENALTY_DESCRIPTOR = std::mem::zeroed();
            let mut ret = 0u32;
            let ok = DeviceIoControl(
                h.0,
                IOCTL_STORAGE_QUERY_PROPERTY,
                &q as *const _ as *const _,
                std::mem::size_of::<STORAGE_PROPERTY_QUERY>() as u32,
                &mut d as *mut _ as *mut _,
                std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>() as u32,
                &mut ret,
                std::ptr::null_mut(),
            );
            (
                ok != 0 && ret as usize >= std::mem::size_of::<DEVICE_SEEK_PENALTY_DESCRIPTOR>(),
                d,
            )
        };
        match (ok, d.IncursSeekPenalty != 0) {
            (false, _) => MediaKind::Unknown,
            (true, true) => MediaKind::Hdd,
            (true, false) => MediaKind::Ssd,
        }
    }

    pub fn background(begin: bool) -> bool {
        let mode = if begin {
            THREAD_MODE_BACKGROUND_BEGIN
        } else {
            THREAD_MODE_BACKGROUND_END
        };
        // SAFETY: pseudo-handle da própria thread; só muda a prioridade dela.
        unsafe { SetThreadPriority(GetCurrentThread(), mode) != 0 }
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn media_kind(_: &std::path::Path) -> super::MediaKind {
        super::MediaKind::Unknown
    }
    pub fn background(_: bool) -> bool {
        false
    }
}
