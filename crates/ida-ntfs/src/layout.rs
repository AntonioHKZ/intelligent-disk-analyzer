//! Localização da própria MFT no volume, inclusive quando ela está tão
//! fragmentada que o registro 0 (`$MFT`) precisa de um `$ATTRIBUTE_LIST`:
//! o `$DATA` fica dividido em trechos guardados em registros de extensão,
//! cada um com a runlist de um intervalo de VCNs.
//!
//! Sem I/O: as leituras do volume chegam por uma função passada pelo chamador.

use crate::bytes::{slice, u16_at, u32_at, u64_at, u8_at};
use crate::record::{apply_fixups, attribute_list_value, unnamed_data_runlist_at, AttrValue};
use crate::runlist::{decode_runlist, Run};
use crate::{FileRef, NtfsError};

/// Entrada de um `$ATTRIBUTE_LIST`: onde está cada trecho de cada atributo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AttrListEntry {
    pub typ: u32,
    /// Comprimento do nome do atributo, em unidades UTF-16 (0 = sem nome).
    pub name_len: u8,
    pub starting_vcn: u64,
    /// Registro que guarda este trecho do atributo.
    pub segment: FileRef,
}

/// Interpreta o valor de um `$ATTRIBUTE_LIST`.
pub fn parse_attribute_list(v: &[u8]) -> Result<Vec<AttrListEntry>, NtfsError> {
    let mut out = Vec::new();
    let mut off = 0usize;
    while off < v.len() {
        let typ = u32_at(v, off).ok_or(NtfsError::BadAttribute)?;
        // Algumas listas terminam com preenchimento zerado.
        if typ == 0 || typ == 0xFFFF_FFFF {
            break;
        }
        let len = u16_at(v, off + 4).ok_or(NtfsError::BadAttribute)? as usize;
        if len < 0x1A || off + len > v.len() {
            return Err(NtfsError::BadAttribute);
        }
        out.push(AttrListEntry {
            typ,
            name_len: u8_at(v, off + 6).ok_or(NtfsError::BadAttribute)?,
            starting_vcn: u64_at(v, off + 8).ok_or(NtfsError::BadAttribute)?,
            segment: FileRef(u64_at(v, off + 16).ok_or(NtfsError::BadAttribute)?),
        });
        off += len;
    }
    Ok(out)
}

/// Erro ao montar a runlist da MFT: estrutura inválida ou falha de leitura.
#[derive(Debug)]
pub enum LayoutError<E> {
    Ntfs(NtfsError),
    Read(E),
}

impl<E> From<NtfsError> for LayoutError<E> {
    fn from(e: NtfsError) -> Self {
        LayoutError::Ntfs(e)
    }
}

/// Geometria do volume necessária para localizar registros.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub bytes_per_sector: usize,
    pub bytes_per_cluster: u64,
    pub record_size: usize,
}

/// LCN do cluster que guarda o VCN `vcn`, se a runlist já o cobre.
fn lcn_of(runs: &[Run], vcn: u64) -> Option<Option<u64>> {
    let mut start = 0u64;
    for r in runs {
        let end = start.checked_add(r.clusters)?;
        if vcn < end {
            return match r.lcn {
                Some(l) => l.checked_add(vcn - start).map(Some),
                None => Some(None),
            };
        }
        start = end;
    }
    None
}

/// Lê `len` bytes de um atributo não residente a partir do byte `offset` do
/// atributo, cluster a cluster (os trechos podem não ser contíguos no disco).
fn read_mapped<E>(
    runs: &[Run],
    g: Geometry,
    offset: u64,
    len: usize,
    read: &mut dyn FnMut(u64, usize) -> Result<Vec<u8>, E>,
) -> Result<Vec<u8>, LayoutError<E>> {
    let bpc = g.bytes_per_cluster;
    let mut out = Vec::with_capacity(len);
    let mut pos = offset;
    while out.len() < len {
        let vcn = pos / bpc;
        let within = pos % bpc;
        let n = ((bpc - within) as usize).min(len - out.len());
        match lcn_of(runs, vcn).ok_or(NtfsError::BadRunlist)? {
            Some(lcn) => {
                let at = lcn
                    .checked_mul(bpc)
                    .and_then(|b| b.checked_add(within))
                    .ok_or(NtfsError::BadRunlist)?;
                let bytes = read(at, n).map_err(LayoutError::Read)?;
                if bytes.len() != n {
                    return Err(NtfsError::TooShort.into());
                }
                out.extend_from_slice(&bytes);
            }
            // Trecho esparso: zeros.
            None => out.resize(out.len() + n, 0),
        }
        pos += n as u64;
    }
    Ok(out)
}

/// Runlist completa do `$DATA` da MFT a partir do registro 0 (já com fixups).
///
/// Sem `$ATTRIBUTE_LIST`, é a runlist do próprio registro 0. Com ela, junta os
/// trechos de cada registro de extensão em ordem de VCN, localizando esses
/// registros com os trechos já conhecidos. `read(offset, len)` lê bytes do
/// volume.
pub fn mft_runlist<E>(
    rec0: &[u8],
    g: Geometry,
    read: &mut dyn FnMut(u64, usize) -> Result<Vec<u8>, E>,
) -> Result<Vec<Run>, LayoutError<E>> {
    if g.bytes_per_cluster == 0 || g.record_size == 0 || g.bytes_per_sector == 0 {
        return Err(NtfsError::BadHeader.into());
    }
    let first = unnamed_data_runlist_at(rec0, 0)?.ok_or(NtfsError::BadAttribute)?;
    let mut runs = decode_runlist(first)?;
    let Some(list) = attribute_list_value(rec0)? else {
        return Ok(runs);
    };
    let list_bytes = match list {
        AttrValue::Resident(v) => v.to_vec(),
        AttrValue::NonResident { runlist, size } => {
            let lruns = decode_runlist(runlist)?;
            let len = usize::try_from(size).map_err(|_| NtfsError::BadAttribute)?;
            // Um `$ATTRIBUTE_LIST` real tem poucos KB; limite contra valores absurdos.
            if len > 16 * 1024 * 1024 {
                return Err(NtfsError::BadAttribute.into());
            }
            read_mapped(&lruns, g, 0, len, read)?
        }
    };
    let mut extents: Vec<AttrListEntry> = parse_attribute_list(&list_bytes)?
        .into_iter()
        .filter(|e| e.typ == crate::record::ATTR_DATA && e.name_len == 0 && e.starting_vcn > 0)
        .collect();
    extents.sort_by_key(|e| e.starting_vcn);
    extents.dedup_by_key(|e| e.starting_vcn);

    for e in extents {
        let covered = runs
            .iter()
            .try_fold(0u64, |s, r| s.checked_add(r.clusters))
            .ok_or(NtfsError::BadRunlist)?;
        if e.starting_vcn != covered {
            // Trechos precisam ser contíguos: nem lacuna nem sobreposição.
            return Err(NtfsError::BadRunlist.into());
        }
        let rec_no = e.segment.record();
        let offset = rec_no
            .checked_mul(g.record_size as u64)
            .ok_or(NtfsError::BadRunlist)?;
        let mut rec = read_mapped(&runs, g, offset, g.record_size, read)?;
        if slice(&rec, 0, 4) != Some(b"FILE") {
            return Err(NtfsError::BadSignature.into());
        }
        apply_fixups(&mut rec, g.bytes_per_sector)?;
        let rl = unnamed_data_runlist_at(&rec, e.starting_vcn)?.ok_or(NtfsError::BadAttribute)?;
        let more = decode_runlist(rl)?;
        if more.is_empty() {
            return Err(NtfsError::BadRunlist.into());
        }
        runs.extend(more);
    }
    Ok(runs)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::testutil::RecordBuilder;
    use std::collections::HashMap;

    const CLUSTER: u64 = 4096;
    const REC: usize = 1024;
    const G: Geometry = Geometry {
        bytes_per_sector: 512,
        bytes_per_cluster: CLUSTER,
        record_size: REC,
    };

    /// Volume falso: bytes gravados por deslocamento absoluto.
    struct Disk(HashMap<u64, u8>);

    impl Disk {
        fn put(&mut self, at: u64, b: &[u8]) {
            for (i, &x) in b.iter().enumerate() {
                self.0.insert(at + i as u64, x);
            }
        }
        fn reader(&self) -> impl FnMut(u64, usize) -> Result<Vec<u8>, ()> + '_ {
            move |at, n| {
                Ok((0..n as u64)
                    .map(|i| *self.0.get(&(at + i)).unwrap_or(&0))
                    .collect())
            }
        }
    }

    fn entry(typ: u32, vcn: u64, seg: u64) -> Vec<u8> {
        let mut e = vec![0u8; 0x20];
        e[0..4].copy_from_slice(&typ.to_le_bytes());
        e[4..6].copy_from_slice(&0x20u16.to_le_bytes());
        e[8..16].copy_from_slice(&vcn.to_le_bytes());
        e[16..24].copy_from_slice(&seg.to_le_bytes());
        e
    }

    fn applied(mut b: Vec<u8>) -> Vec<u8> {
        apply_fixups(&mut b, 512).unwrap();
        b
    }

    #[test]
    fn unfragmented_mft_uses_record_zero_runlist() {
        let rec0 = RecordBuilder::new(REC, 1)
            .file_name(5, "$MFT", 3)
            .nonres(
                0x80,
                "",
                0,
                0,
                4 * CLUSTER,
                4 * CLUSTER,
                None,
                &[0x11, 0x04, 0x64, 0x00],
            )
            .build();
        let disk = Disk(HashMap::new());
        let runs = mft_runlist(&applied(rec0), G, &mut disk.reader()).unwrap();
        assert_eq!(
            runs,
            vec![Run {
                lcn: Some(100),
                clusters: 4
            }]
        );
    }

    /// `$DATA` da MFT em três trechos: registro 0 (VCN 0–3, LCN 100), registro 2
    /// (VCN 4–7, LCN 200) e registro 3 (VCN 8–9, LCN 50, deslocamento negativo
    /// no início do trecho é relativo a zero).
    #[test]
    fn fragmented_mft_joins_extents_from_extension_records() {
        let mut list = entry(0x10, 0, 0);
        list.extend(entry(0x80, 0, 0));
        list.extend(entry(0x80, 8, 3)); // fora de ordem de propósito
        list.extend(entry(0x80, 4, 2));
        let rec0 = RecordBuilder::new(REC, 1)
            .attribute_list(&list)
            .file_name(5, "$MFT", 3)
            .nonres(
                0x80,
                "",
                0,
                0,
                10 * CLUSTER,
                10 * CLUSTER,
                None,
                &[0x11, 0x04, 0x64, 0x00],
            )
            .build();
        let ext2 = RecordBuilder::new(REC, 1)
            .base(0)
            .nonres(0x80, "", 0, 4, 0, 0, None, &[0x21, 0x04, 0xC8, 0x00, 0x00])
            .build();
        let ext3 = RecordBuilder::new(REC, 1)
            .base(0)
            .nonres(0x80, "", 0, 8, 0, 0, None, &[0x11, 0x02, 0x32, 0x00])
            .build();
        let mut disk = Disk(HashMap::new());
        // Registros 2 e 3 ficam no primeiro trecho (LCN 100), 1 KB cada.
        disk.put(100 * CLUSTER + 2 * REC as u64, &ext2);
        disk.put(100 * CLUSTER + 3 * REC as u64, &ext3);
        let runs = mft_runlist(&applied(rec0), G, &mut disk.reader()).unwrap();
        assert_eq!(
            runs,
            vec![
                Run {
                    lcn: Some(100),
                    clusters: 4
                },
                Run {
                    lcn: Some(200),
                    clusters: 4
                },
                Run {
                    lcn: Some(50),
                    clusters: 2
                },
            ]
        );
    }

    #[test]
    fn non_resident_attribute_list_is_read_from_disk() {
        let mut list = entry(0x80, 0, 0);
        list.extend(entry(0x80, 4, 2));
        let rec0 = RecordBuilder::new(REC, 1)
            .nonres(
                0x20,
                "",
                0,
                0,
                CLUSTER,
                list.len() as u64,
                None,
                &[0x11, 0x01, 0x0A, 0x00],
            )
            .file_name(5, "$MFT", 3)
            .nonres(
                0x80,
                "",
                0,
                0,
                8 * CLUSTER,
                8 * CLUSTER,
                None,
                &[0x11, 0x04, 0x64, 0x00],
            )
            .build();
        let ext2 = RecordBuilder::new(REC, 1)
            .base(0)
            .nonres(0x80, "", 0, 4, 0, 0, None, &[0x21, 0x04, 0xC8, 0x00, 0x00])
            .build();
        let mut disk = Disk(HashMap::new());
        disk.put(10 * CLUSTER, &list);
        disk.put(100 * CLUSTER + 2 * REC as u64, &ext2);
        let runs = mft_runlist(&applied(rec0), G, &mut disk.reader()).unwrap();
        assert_eq!(runs.iter().map(|r| r.clusters).sum::<u64>(), 8);
        assert_eq!(
            runs[1],
            Run {
                lcn: Some(200),
                clusters: 4
            }
        );
    }

    #[test]
    fn gap_between_extents_and_bad_extension_are_rejected() {
        // Trecho em VCN 6, mas o primeiro cobre só 0–3: lacuna.
        let mut list = entry(0x80, 0, 0);
        list.extend(entry(0x80, 6, 2));
        let rec0 = RecordBuilder::new(REC, 1)
            .attribute_list(&list)
            .nonres(
                0x80,
                "",
                0,
                0,
                8 * CLUSTER,
                8 * CLUSTER,
                None,
                &[0x11, 0x04, 0x64, 0x00],
            )
            .build();
        let disk = Disk(HashMap::new());
        assert!(matches!(
            mft_runlist(&applied(rec0.clone()), G, &mut disk.reader()),
            Err(LayoutError::Ntfs(NtfsError::BadRunlist))
        ));

        // Registro de extensão ausente (zeros no disco): assinatura inválida, sem pânico.
        let mut list = entry(0x80, 0, 0);
        list.extend(entry(0x80, 4, 2));
        let rec0 = RecordBuilder::new(REC, 1)
            .attribute_list(&list)
            .nonres(
                0x80,
                "",
                0,
                0,
                8 * CLUSTER,
                8 * CLUSTER,
                None,
                &[0x11, 0x04, 0x64, 0x00],
            )
            .build();
        assert!(matches!(
            mft_runlist(&applied(rec0), G, &mut disk.reader()),
            Err(LayoutError::Ntfs(NtfsError::BadSignature))
        ));
    }

    #[test]
    fn attribute_list_parsing_rejects_bad_lengths() {
        let mut e = entry(0x80, 0, 0);
        e[4..6].copy_from_slice(&0x08u16.to_le_bytes());
        assert_eq!(parse_attribute_list(&e), Err(NtfsError::BadAttribute));
        let mut e = entry(0x80, 0, 0);
        e[4..6].copy_from_slice(&0x40u16.to_le_bytes());
        assert_eq!(parse_attribute_list(&e), Err(NtfsError::BadAttribute));
        assert_eq!(parse_attribute_list(&[0u8; 32]), Ok(vec![]));
    }
}
