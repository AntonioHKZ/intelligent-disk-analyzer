//! Espaço não contabilizado: a diferença entre o que o volume diz estar em
//! uso e o que o índice soma, explicada.
//!
//! A diferença tem duas partes:
//! - itens conhecidos fora do índice, com tamanho medido sem administrador
//!   (MFT, `$Bitmap`, USN Journal e reserva do NTFS);
//! - o resíduo, que vem de lugares que a varredura não conseguiu ler. Para ele
//!   o relatório dá as causas possíveis, sem inventar tamanhos.
//!
//! Com o backend `mft`, os metadados do NTFS já estão no índice e não entram
//! como itens conhecidos.

use crate::{Backend, ScanOutcome};

/// Item conhecido fora do índice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SpaceKind {
    /// Tabela de arquivos do NTFS (`$MFT`), pelo tamanho de dados válidos.
    NtfsMft,
    /// Mapa de clusters livres do NTFS (`$Bitmap`).
    NtfsBitmap,
    /// Diário de alterações (`$Extend\$UsnJrnl`), estimado pelo intervalo ativo.
    UsnJournal,
    /// Clusters reservados pelo próprio NTFS.
    NtfsReserved,
}

impl SpaceKind {
    pub fn describe(self) -> &'static str {
        match self {
            SpaceKind::NtfsMft => "tabela de arquivos do NTFS ($MFT)",
            SpaceKind::NtfsBitmap => "mapa de clusters do NTFS ($Bitmap)",
            SpaceKind::UsnJournal => "diário de alterações (USN Journal), estimado",
            SpaceKind::NtfsReserved => "reserva do NTFS",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SpaceItem {
    pub kind: SpaceKind,
    pub bytes: u64,
}

/// Causa possível para o resíduo, sem tamanho conhecido.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResidualCause {
    /// Pastas que a varredura não pôde abrir (o conteúdo não foi somado).
    AccessDenied { folders: u64 },
    /// Cópias de sombra e pontos de restauração (`System Volume Information`),
    /// legíveis só com administrador.
    ShadowCopies,
    /// Fluxos de dados alternativos: a enumeração de diretórios não os mostra.
    AlternateStreams,
    /// O índice soma mais que o volume diz usar: hard links ou arquivos
    /// alterados durante a varredura.
    IndexExceedsVolume,
}

impl ResidualCause {
    pub fn describe(self) -> String {
        match self {
            ResidualCause::AccessDenied { folders } => {
                format!("{folders} pasta(s) sem permissão de leitura: o conteúdo não foi somado")
            }
            ResidualCause::ShadowCopies => {
                "cópias de sombra e pontos de restauração (System Volume Information), \
                 legíveis só com administrador"
                    .into()
            }
            ResidualCause::AlternateStreams => {
                "fluxos de dados alternativos (ADS), que a enumeração não mostra".into()
            }
            ResidualCause::IndexExceedsVolume => {
                "o índice soma mais que o volume usa: arquivos alterados durante a varredura".into()
            }
        }
    }
}

/// Relatório de espaço de um volume.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpaceReport {
    pub volume_total: u64,
    pub volume_used: u64,
    /// Alocado somado pelo índice.
    pub indexed: u64,
    pub known: Vec<SpaceItem>,
    /// `volume_used - indexed - known`; negativo se o índice passar do volume.
    pub residual: i64,
    /// Causas possíveis do resíduo. Vazio quando ele é desprezível.
    pub causes: Vec<ResidualCause>,
}

impl SpaceReport {
    /// Diferença total entre o usado no volume e o índice (itens conhecidos + resíduo).
    pub fn unaccounted(&self) -> i64 {
        self.volume_used as i64 - self.indexed as i64
    }
}

/// Dados do NTFS obtidos sem administrador.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NtfsInfo {
    pub mft_bytes: u64,
    pub bitmap_bytes: u64,
    pub reserved_bytes: u64,
    /// `None` quando o volume não tem USN Journal ativo.
    pub usn_bytes: Option<u64>,
}

/// Entradas do cálculo, separadas das consultas ao sistema para teste.
#[derive(Clone, Copy, Debug)]
pub struct SpaceInputs {
    pub volume_total: u64,
    pub volume_free: u64,
    pub indexed: u64,
    pub backend: Backend,
    pub access_denied: u64,
    pub ntfs: Option<NtfsInfo>,
    pub shadow_folder_denied: bool,
}

/// Resíduo abaixo disto (ou de 0,1% do usado) não precisa de explicação.
const NEGLIGIBLE: u64 = 64 * 1024 * 1024;

pub fn build_report(i: SpaceInputs) -> SpaceReport {
    let used = i.volume_total.saturating_sub(i.volume_free);
    let mut known = Vec::new();
    // Com a MFT, os metadados já são entradas do índice.
    if let (Some(n), false) = (i.ntfs, i.backend == Backend::Mft) {
        for (kind, bytes) in [
            (SpaceKind::NtfsMft, n.mft_bytes),
            (SpaceKind::NtfsBitmap, n.bitmap_bytes),
            (SpaceKind::UsnJournal, n.usn_bytes.unwrap_or(0)),
            (SpaceKind::NtfsReserved, n.reserved_bytes),
        ] {
            if bytes > 0 {
                known.push(SpaceItem { kind, bytes });
            }
        }
    }
    let known_sum: u64 = known.iter().map(|k| k.bytes).sum();
    let residual = used as i128 - i.indexed as i128 - known_sum as i128;
    let residual = residual.clamp(i64::MIN as i128, i64::MAX as i128) as i64;

    let mut causes = Vec::new();
    let threshold = NEGLIGIBLE.max(used / 1000) as i64;
    if residual > threshold {
        if i.access_denied > 0 {
            causes.push(ResidualCause::AccessDenied {
                folders: i.access_denied,
            });
        }
        if i.shadow_folder_denied {
            causes.push(ResidualCause::ShadowCopies);
        }
        if i.backend != Backend::Mft {
            causes.push(ResidualCause::AlternateStreams);
        }
    } else if residual < -threshold {
        causes.push(ResidualCause::IndexExceedsVolume);
    }
    SpaceReport {
        volume_total: i.volume_total,
        volume_used: used,
        indexed: i.indexed,
        known,
        residual,
        causes,
    }
}

/// Relatório de espaço de uma varredura feita na raiz de um volume.
/// `None` para pastas que não são a raiz, para o backend portátil (que não
/// conhece o espaço alocado) e fora do Windows.
pub fn explain(root: &std::path::Path, out: &ScanOutcome) -> Option<SpaceReport> {
    if out.backend == Backend::Portable || out.cancelled || !is_volume_root(root) {
        return None;
    }
    let idx = &out.index;
    let shadow_folder_denied = idx
        .find_child(ida_index::Index::ROOT, "System Volume Information")
        .is_some_and(|n| idx.flags(n) & ida_index::flags::ACCESS_DENIED != 0);
    let (total, free) = sys::volume_space(root)?;
    let ntfs = if out.filesystem.as_deref() == Some("NTFS") {
        sys::ntfs_info(root)
    } else {
        None
    };
    Some(build_report(SpaceInputs {
        volume_total: total,
        volume_free: free,
        indexed: idx.totals(ida_index::Index::ROOT).allocated,
        backend: out.backend,
        access_denied: out.counters.access_denied,
        ntfs,
        shadow_folder_denied,
    }))
}

fn is_volume_root(p: &std::path::Path) -> bool {
    let s = p.to_string_lossy();
    let s = s.strip_prefix(r"\\?\").unwrap_or(&s);
    let b = s.as_bytes();
    b.len() >= 2
        && b[0].is_ascii_alphabetic()
        && b[1] == b':'
        && (b.len() == 2 || (b.len() == 3 && (b[2] == b'\\' || b[2] == b'/')))
}

#[cfg(windows)]
pub use sys::{ntfs_info, volume_space};

#[cfg(windows)]
pub(crate) mod sys {
    use std::path::Path;

    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetDiskFreeSpaceExW, FILE_FLAG_BACKUP_SEMANTICS, FILE_READ_ATTRIBUTES,
        FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::Ioctl::{
        FSCTL_GET_NTFS_VOLUME_DATA, FSCTL_QUERY_USN_JOURNAL, NTFS_VOLUME_DATA_BUFFER,
        USN_JOURNAL_DATA_V0,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;

    use crate::win_api::{wide_extended, Handle};

    /// Tamanho total e livre do volume que contém `p`, em bytes.
    pub fn volume_space(p: &Path) -> Option<(u64, u64)> {
        let w = wide_extended(p);
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: caminho terminado em zero; saídas são variáveis locais.
        let ok = unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) };
        (ok != 0).then_some((total, free))
    }

    /// Abre a pasta raiz só para ler atributos: as consultas abaixo funcionam
    /// sem administrador por esse handle (o do volume exigiria).
    pub(crate) fn open_root(p: &Path) -> Option<Handle> {
        let w = wide_extended(p);
        // SAFETY: caminho terminado em zero; acesso apenas de leitura de atributos.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                FILE_READ_ATTRIBUTES,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                std::ptr::null(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS,
                std::ptr::null_mut(),
            )
        };
        (h != windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE).then_some(Handle(h))
    }

    pub(crate) fn ioctl<T>(h: &Handle, code: u32) -> Option<T> {
        // SAFETY: `T` é uma estrutura C simples (só inteiros), zerada e com o
        // tamanho informado; o sistema escreve no máximo esse tamanho.
        unsafe {
            let mut out: T = std::mem::zeroed();
            let mut ret = 0u32;
            let ok = DeviceIoControl(
                h.0,
                code,
                std::ptr::null(),
                0,
                &mut out as *mut T as *mut _,
                std::mem::size_of::<T>() as u32,
                &mut ret,
                std::ptr::null_mut(),
            );
            (ok != 0).then_some(out)
        }
    }

    /// Metadados do NTFS do volume que contém `p`, sem administrador.
    pub fn ntfs_info(p: &Path) -> Option<super::NtfsInfo> {
        let h = open_root(p)?;
        let vd: NTFS_VOLUME_DATA_BUFFER = ioctl(&h, FSCTL_GET_NTFS_VOLUME_DATA)?;
        let bpc = u64::from(vd.BytesPerCluster);
        let clusters = vd.TotalClusters.max(0) as u64;
        let bitmap = clusters.div_ceil(8).div_ceil(bpc.max(1)) * bpc;
        let usn = ioctl::<USN_JOURNAL_DATA_V0>(&h, FSCTL_QUERY_USN_JOURNAL).map(|j| {
            // O $J é esparso: só o intervalo ativo ocupa disco, até o máximo configurado.
            let active = (j.NextUsn - j.FirstUsn).max(0) as u64;
            active.min(j.MaximumSize + j.AllocationDelta)
        });
        Some(super::NtfsInfo {
            mft_bytes: vd.MftValidDataLength.max(0) as u64,
            bitmap_bytes: bitmap,
            reserved_bytes: (vd.TotalReserved.max(0) as u64).saturating_mul(bpc),
            usn_bytes: usn,
        })
    }
}

#[cfg(not(windows))]
mod sys {
    pub fn volume_space(_: &std::path::Path) -> Option<(u64, u64)> {
        None
    }
    pub fn ntfs_info(_: &std::path::Path) -> Option<super::NtfsInfo> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GB: u64 = 1_000_000_000;

    fn inputs(backend: Backend) -> SpaceInputs {
        SpaceInputs {
            volume_total: 1000 * GB,
            volume_free: 150 * GB,
            indexed: 820 * GB,
            backend,
            access_denied: 179,
            ntfs: Some(NtfsInfo {
                mft_bytes: GB / 2,
                bitmap_bytes: 30_000_000,
                reserved_bytes: 0,
                usn_bytes: Some(32_000_000),
            }),
            shadow_folder_denied: true,
        }
    }

    #[test]
    fn win_api_residual_lists_causes_and_known_items() {
        let r = build_report(inputs(Backend::WinApi));
        assert_eq!(r.volume_used, 850 * GB);
        assert_eq!(r.unaccounted(), 30 * GB as i64);
        assert_eq!(r.known.len(), 3, "reserva zerada não entra");
        let known: u64 = r.known.iter().map(|k| k.bytes).sum();
        assert_eq!(r.residual, (30 * GB - known) as i64);
        assert_eq!(
            r.causes,
            vec![
                ResidualCause::AccessDenied { folders: 179 },
                ResidualCause::ShadowCopies,
                ResidualCause::AlternateStreams,
            ]
        );
    }

    #[test]
    fn mft_backend_does_not_count_metadata_twice() {
        let mut i = inputs(Backend::Mft);
        i.indexed = 850 * GB - 10_000_000; // resíduo de 10 MB: desprezível
        i.access_denied = 0;
        let r = build_report(i);
        assert!(r.known.is_empty());
        assert_eq!(r.residual, 10_000_000);
        assert!(r.causes.is_empty());
    }

    #[test]
    fn index_larger_than_volume_is_flagged() {
        let mut i = inputs(Backend::WinApi);
        i.indexed = 900 * GB;
        let r = build_report(i);
        assert!(r.residual < 0);
        assert_eq!(r.causes, vec![ResidualCause::IndexExceedsVolume]);
    }

    #[test]
    fn only_volume_roots_qualify() {
        for p in [r"C:\", "C:", r"\\?\D:\", "d:/"] {
            assert!(is_volume_root(std::path::Path::new(p)), "{p}");
        }
        for p in [r"C:\Users", r"\\server\share", "/home", ""] {
            assert!(!is_volume_root(std::path::Path::new(p)), "{p}");
        }
    }
}
