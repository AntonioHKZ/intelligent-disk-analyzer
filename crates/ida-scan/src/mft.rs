//! Backend de leitura direta da MFT (NTFS). Exige administrador.
//!
//! Abre o volume (`\\.\C:`) somente para leitura, localiza a MFT pelo
//! registro 0 e lê todos os registros em blocos grandes e sequenciais.
//! Cada registro é interpretado por `ida-ntfs`, que nunca entra em pânico.

use std::collections::HashMap;
use std::io;
use std::path::Path;
use std::sync::atomic::Ordering;

use ida_index::{flags, EntryMeta, Index, IndexBuilder};
use ida_ntfs::{mft_runlist, parse_record, FileName, Geometry, LayoutError, NtfsError, Record};
use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, GENERIC_READ, INVALID_HANDLE_VALUE};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, SetFilePointerEx, FILE_BEGIN, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows_sys::Win32::System::Ioctl::{FSCTL_GET_NTFS_VOLUME_DATA, NTFS_VOLUME_DATA_BUFFER};
use windows_sys::Win32::System::IO::DeviceIoControl;

use crate::win_api::{flags_from_attributes, volume_fs, Handle};
use crate::{root_display_name, ScanControl, ScanCounters, ScanError};

const ROOT_RECORD: u64 = 5;
const CHUNK: usize = 4 * 1024 * 1024;

fn drive_letter(root: &Path) -> Option<char> {
    let s = root.to_str()?;
    let s = s.strip_prefix(r"\\?\").unwrap_or(s);
    let mut c = s.chars();
    let l = c.next()?;
    let rest: String = c.collect();
    (l.is_ascii_alphabetic() && (rest == ":" || rest == r":\" || rest == ":/"))
        .then(|| l.to_ascii_uppercase())
}

pub(crate) fn open_volume(letter: char) -> Result<Handle, ScanError> {
    let path: Vec<u16> = format!(r"\\.\{letter}:")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: caminho terminado em zero; acesso GENERIC_READ apenas.
    let h = unsafe {
        CreateFileW(
            path.as_ptr(),
            GENERIC_READ,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            std::ptr::null(),
            OPEN_EXISTING,
            0,
            std::ptr::null_mut(),
        )
    };
    if h == INVALID_HANDLE_VALUE {
        let e = io::Error::last_os_error();
        return Err(if e.raw_os_error() == Some(ERROR_ACCESS_DENIED as i32) {
            ScanError::NeedsElevation
        } else {
            e.into()
        });
    }
    Ok(Handle(h))
}

fn volume_data(h: &Handle) -> io::Result<NTFS_VOLUME_DATA_BUFFER> {
    // SAFETY: estrutura de dados simples, zerada e com tamanho informado.
    unsafe {
        let mut vd: NTFS_VOLUME_DATA_BUFFER = std::mem::zeroed();
        let mut ret = 0u32;
        let ok = DeviceIoControl(
            h.0,
            FSCTL_GET_NTFS_VOLUME_DATA,
            std::ptr::null(),
            0,
            &mut vd as *mut _ as *mut _,
            std::mem::size_of::<NTFS_VOLUME_DATA_BUFFER>() as u32,
            &mut ret,
            std::ptr::null_mut(),
        );
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(vd)
    }
}

fn read_at(h: &Handle, offset: u64, buf: &mut [u8]) -> io::Result<()> {
    // SAFETY: buffer válido com tamanho informado; handle aberto para leitura.
    unsafe {
        if SetFilePointerEx(h.0, offset as i64, std::ptr::null_mut(), FILE_BEGIN) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut read = 0u32;
        if ReadFile(
            h.0,
            buf.as_mut_ptr(),
            buf.len() as u32,
            &mut read,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        if read as usize != buf.len() {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "leitura curta do volume",
            ));
        }
    }
    Ok(())
}

/// Lê `len` bytes em `offset`. Leituras de volume exigem deslocamento e
/// tamanho múltiplos do setor: lê o intervalo alinhado e recorta.
fn read_aligned(h: &Handle, offset: u64, len: usize, sector: u64) -> io::Result<Vec<u8>> {
    let start = offset / sector * sector;
    let end = (offset + len as u64).div_ceil(sector) * sector;
    let mut buf = vec![0u8; (end - start) as usize];
    read_at(h, start, &mut buf)?;
    let from = (offset - start) as usize;
    Ok(buf[from..from + len].to_vec())
}

/// Envia um nome ao índice, com o nome exato quando ele não é Unicode válido.
fn push_name(b: &mut IndexBuilder, n: &FileName, m: EntryMeta) {
    match &n.raw {
        Some(w) => b.push_exact(&n.name, w, m),
        None => b.push(&n.name, m),
    }
}

/// Registro base em uso sem nenhum `$FILE_NAME` próprio: os nomes estão em
/// registros de extensão. Guarda o que o registro base já disse.
#[derive(Clone, Copy, Default)]
struct Nameless {
    logical: u64,
    allocated: u64,
    flags: u16,
    modified: u64,
}

struct Collector {
    b: IndexBuilder,
    /// Tamanho do cluster do volume, para descontar trechos esparsos.
    cluster: u64,
    ext: Vec<(u64, Record)>,
    nameless: HashMap<u64, Nameless>,
    counters: ScanCounters,
}

impl Collector {
    fn new(b: IndexBuilder, cluster: u64) -> Self {
        Collector {
            b,
            cluster,
            ext: Vec::new(),
            nameless: HashMap::new(),
            counters: ScanCounters::default(),
        }
    }

    fn entry_flags(r: &Record, recno: u64) -> u16 {
        let mut f = flags_from_attributes(ida_ntfs::attr::from_disk(r.file_attributes));
        if r.is_dir {
            f |= flags::DIR;
        }
        if r.reparse_tag.is_some() {
            f |= flags::REPARSE;
        }
        if r.ads_allocated > 0 || r.ads_logical > 0 {
            f |= flags::ADS;
        }
        if recno < 27 && r.names.first().is_some_and(|n| n.name.starts_with('$')) {
            f |= flags::FS_METADATA;
        }
        f
    }

    fn record(&mut self, recno: u64, r: Record) {
        if let Some(base) = r.base {
            self.ext.push((base.record(), r));
            return;
        }
        let f = Self::entry_flags(&r, recno);
        let ads = r.ads_allocated_on_disk(self.cluster);
        let (logical, allocated) = if r.is_dir {
            (0, r.index_allocated.saturating_add(ads))
        } else {
            (
                r.logical,
                r.allocated_on_disk(self.cluster).saturating_add(ads),
            )
        };
        if r.names.is_empty() {
            // Mesmo sem tamanho, o registro precisa existir com a chave `recno`:
            // os filhos apontam para ela.
            self.nameless.insert(
                recno,
                Nameless {
                    logical,
                    allocated,
                    flags: f,
                    modified: r.modified,
                },
            );
            return;
        }
        let multi = !r.is_dir && (r.names.len() > 1 || r.link_count > 1);
        for (i, n) in r.names.iter().enumerate() {
            let key = if i == 0 {
                recno
            } else {
                recno | ((i as u64) << 48)
            };
            push_name(
                &mut self.b,
                n,
                EntryMeta {
                    key,
                    parent_key: n.parent.record(),
                    flags: f | if n.lossy { flags::NAME_LOSSY } else { 0 },
                    logical,
                    allocated,
                    file_id: multi.then_some(u128::from(recno)),
                    modified: r.modified,
                },
            );
        }
    }

    /// Registros de extensão: dados e nomes que não couberam no registro base.
    fn finish_extensions(&mut self) {
        let ext = std::mem::take(&mut self.ext);
        let mut extra_names: HashMap<u64, u64> = HashMap::new();
        for (base, r) in ext {
            let (l, a) = (
                r.logical.saturating_add(r.ads_logical),
                r.allocated_on_disk(self.cluster)
                    .saturating_add(r.ads_allocated_on_disk(self.cluster))
                    .saturating_add(r.index_allocated),
            );
            if l > 0 || a > 0 {
                match self.nameless.get_mut(&base) {
                    Some(s) => {
                        s.logical = s.logical.saturating_add(l);
                        s.allocated = s.allocated.saturating_add(a);
                    }
                    None => self.b.adjust_size(base, l, a),
                }
            }
            for n in &r.names {
                let lossy = if n.lossy { flags::NAME_LOSSY } else { 0 };
                // O primeiro nome de um registro base sem nomes próprios usa a
                // chave do registro: é por ela que os filhos encontram a pasta.
                if let Some(s) = self.nameless.remove(&base) {
                    let is_dir = s.flags & flags::DIR != 0;
                    push_name(
                        &mut self.b,
                        n,
                        EntryMeta {
                            key: base,
                            parent_key: n.parent.record(),
                            flags: s.flags | lossy,
                            logical: s.logical,
                            allocated: s.allocated,
                            file_id: (!is_dir).then_some(u128::from(base)),
                            modified: s.modified,
                        },
                    );
                    continue;
                }
                let i = extra_names.entry(base).or_insert(0);
                *i += 1;
                push_name(
                    &mut self.b,
                    n,
                    EntryMeta {
                        key: base | ((0x8000 + *i) << 48),
                        parent_key: n.parent.record(),
                        flags: lossy,
                        logical: 0,
                        allocated: 0,
                        file_id: Some(u128::from(base)),
                        modified: 0,
                    },
                );
            }
        }
    }
}

pub fn scan(
    root: &Path,
    ctl: &ScanControl,
) -> Result<(Index, ScanCounters, Option<String>), ScanError> {
    let letter = drive_letter(root).ok_or_else(|| {
        ScanError::Unsupported("a leitura da MFT exige a raiz de um volume, como C:\\".into())
    })?;
    let fs = volume_fs(root);
    if fs.as_deref() != Some("NTFS") {
        return Err(ScanError::Unsupported(format!(
            "o volume não é NTFS ({})",
            fs.as_deref().unwrap_or("desconhecido")
        )));
    }
    let h = open_volume(letter)?;
    let vd = volume_data(&h)?;
    let bps = vd.BytesPerSector as usize;
    let bpc = vd.BytesPerCluster as u64;
    let rec = vd.BytesPerFileRecordSegment as usize;
    if bps == 0 || bpc == 0 || rec == 0 || CHUNK % rec != 0 || rec % bps != 0 {
        return Err(ScanError::Unsupported(
            "geometria de volume inesperada".into(),
        ));
    }
    let total_records = vd.MftValidDataLength.max(0) as u64 / rec as u64;

    let mut rec0 = vec![0u8; rec];
    read_at(&h, vd.MftStartLcn.max(0) as u64 * bpc, &mut rec0)?;
    parse_record(&mut rec0, bps).map_err(ScanError::Ntfs)?;
    // Inclui MFT fragmentada: com `$ATTRIBUTE_LIST` no registro 0, os trechos
    // do `$DATA` são lidos dos registros de extensão.
    let geometry = Geometry {
        bytes_per_sector: bps,
        bytes_per_cluster: bpc,
        record_size: rec,
    };
    let runs = mft_runlist(&rec0, geometry, &mut |at, n| {
        read_aligned(&h, at, n, bps as u64)
    })
    .map_err(|e| match e {
        LayoutError::Ntfs(e) => ScanError::Ntfs(e),
        LayoutError::Read(e) => ScanError::Io(e),
    })?;

    let mut c = Collector::new(
        IndexBuilder::new(ROOT_RECORD, root_display_name(root))
            .with_capacity(total_records as usize),
        bpc,
    );
    let mut buf = vec![0u8; CHUNK];
    let mut recno: u64 = 0;
    'runs: for run in runs {
        let bad = || ScanError::Ntfs(NtfsError::BadRunlist);
        let run_bytes = run.clusters.checked_mul(bpc).ok_or_else(bad)?;
        let Some(lcn) = run.lcn else {
            recno = recno.saturating_add(run_bytes / rec as u64);
            continue;
        };
        let mut off = lcn.checked_mul(bpc).ok_or_else(bad)?;
        let mut remaining = run_bytes;
        while remaining > 0 {
            if recno >= total_records || ctl.is_cancelled() {
                break 'runs;
            }
            let n = (remaining.min(CHUNK as u64) as usize) / rec * rec;
            if n == 0 {
                break;
            }
            read_at(&h, off, &mut buf[..n])?;
            for slot in buf[..n].chunks_exact_mut(rec) {
                if recno >= total_records {
                    break;
                }
                match parse_record(slot, bps) {
                    Ok(r) if r.in_use => c.record(recno, r),
                    Ok(_) => {}
                    Err(NtfsError::BadSignature) if slot[..4] == [0; 4] => {}
                    Err(_) => c.counters.corrupt_records += 1,
                }
                recno += 1;
            }
            ctl.entries.store(c.b.len() as u64, Ordering::Relaxed);
            ctl.bytes.fetch_add(n as u64, Ordering::Relaxed);
            off += n as u64;
            remaining -= n as u64;
        }
    }
    c.finish_extensions();
    let counters = c.counters;
    Ok((c.b.finish(), counters, fs))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ida_ntfs::FileRef;

    const CLUSTER: u64 = 4096;

    fn name(parent: u64, s: &str) -> FileName {
        FileName {
            parent: FileRef(parent),
            name: s.into(),
            namespace: 1,
            lossy: false,
            raw: None,
        }
    }

    fn collect(records: Vec<(u64, Record)>) -> Index {
        let mut c = Collector::new(IndexBuilder::new(ROOT_RECORD, "C:"), CLUSTER);
        for (recno, r) in records {
            c.record(recno, r);
        }
        c.finish_extensions();
        c.b.finish()
    }

    /// Pasta cujo `$FILE_NAME` só existe num registro de extensão: os filhos
    /// precisam encontrá-la pela chave do registro base.
    #[test]
    fn folder_named_only_in_extension_keeps_its_children() {
        let base = Record {
            in_use: true,
            is_dir: true,
            index_allocated: 8192,
            ..Default::default()
        };
        let ext = Record {
            in_use: true,
            base: Some(FileRef(100 | (1 << 48))),
            names: vec![name(ROOT_RECORD, "Pasta")],
            ..Default::default()
        };
        let child = Record {
            in_use: true,
            names: vec![name(100, "a.txt")],
            logical: 10,
            allocated: CLUSTER,
            ..Default::default()
        };
        // O filho vem antes da extensão, como na leitura sequencial da MFT.
        let idx = collect(vec![(100, base), (150, child), (300, ext)]);
        assert_eq!(idx.stats().orphans, 0);
        let dir = idx.lookup(["Pasta"]).expect("pasta indexada");
        assert!(idx.is_dir(dir));
        assert_eq!(idx.own_size(dir).1, 8192);
        let f = idx.lookup(["Pasta", "a.txt"]).expect("filho sob a pasta");
        assert_eq!(idx.own_size(f), (10, CLUSTER));
    }

    /// 0x40000 no `$STANDARD_INFORMATION` é "tem atributos estendidos", não nuvem.
    #[test]
    fn ea_bit_is_not_cloud() {
        let ea = Record {
            in_use: true,
            names: vec![name(ROOT_RECORD, "kernel32.dll")],
            file_attributes: ida_ntfs::attr::EA_ON_DISK,
            ..Default::default()
        };
        let cloud = Record {
            in_use: true,
            names: vec![name(ROOT_RECORD, "na-nuvem.docx")],
            file_attributes: ida_ntfs::attr::RECALL_ON_DATA_ACCESS,
            ..Default::default()
        };
        let idx = collect(vec![(40, ea), (41, cloud)]);
        let ea = idx.lookup(["kernel32.dll"]).unwrap();
        let cloud = idx.lookup(["na-nuvem.docx"]).unwrap();
        assert_eq!(idx.flags(ea) & flags::CLOUD, 0);
        assert_ne!(idx.flags(cloud) & flags::CLOUD, 0);
    }

    /// `$BadClus:$Bad` tem o tamanho do volume, mas nenhum cluster no disco.
    #[test]
    fn bad_clusters_stream_is_not_allocated() {
        let bad = Record {
            in_use: true,
            names: vec![name(ROOT_RECORD, "$BadClus")],
            has_data: true,
            ads_logical: 1000 * CLUSTER,
            ads_allocated: 1000 * CLUSTER,
            ads_sparse_clusters: 1000,
            ..Default::default()
        };
        let idx = collect(vec![(8, bad)]);
        let n = idx.lookup(["$BadClus"]).unwrap();
        assert_eq!(idx.own_size(n).1, 0);
        assert_eq!(idx.totals(Index::ROOT).allocated, 0);
    }
}
