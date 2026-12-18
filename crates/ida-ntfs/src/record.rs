//! Registros de arquivo da MFT (`FILE`).

use crate::bytes::{slice, u16_at, u32_at, u64_at, u8_at};
use crate::NtfsError;

pub const ATTR_STANDARD_INFORMATION: u32 = 0x10;
pub const ATTR_ATTRIBUTE_LIST: u32 = 0x20;
pub const ATTR_FILE_NAME: u32 = 0x30;
pub const ATTR_DATA: u32 = 0x80;
pub const ATTR_INDEX_ALLOCATION: u32 = 0xA0;
pub const ATTR_REPARSE_POINT: u32 = 0xC0;
const ATTR_END: u32 = 0xFFFF_FFFF;

const FLAG_IN_USE: u16 = 0x01;
const FLAG_DIRECTORY: u16 = 0x02;
const ATTR_FLAG_COMPRESSED: u16 = 0x0001;
const ATTR_FLAG_SPARSE: u16 = 0x8000;

/// Espaço de nomes de um `$FILE_NAME`. O 2 (só DOS 8.3) é um nome curto
/// duplicado e não representa outro link.
pub const NAMESPACE_DOS: u8 = 2;

/// Referência de arquivo: 48 bits de número de registro + 16 de sequência.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct FileRef(pub u64);

impl FileRef {
    pub fn record(self) -> u64 {
        self.0 & 0x0000_FFFF_FFFF_FFFF
    }
    pub fn sequence(self) -> u16 {
        (self.0 >> 48) as u16
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileName {
    pub parent: FileRef,
    pub name: String,
    pub namespace: u8,
    /// O nome tinha UTF-16 inválido e foi convertido com substituições.
    pub lossy: bool,
    /// Nome original em UTF-16, presente só quando `lossy`.
    pub raw: Option<Box<[u16]>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Record {
    pub record_number: u32,
    pub sequence: u16,
    pub link_count: u16,
    pub in_use: bool,
    pub is_dir: bool,
    /// Para registros de extensão, o registro base a que pertencem.
    pub base: Option<FileRef>,
    /// Nomes que representam links (nomes só-DOS já excluídos).
    pub names: Vec<FileName>,
    /// Atributos de arquivo do `$STANDARD_INFORMATION` (0 se ausente).
    pub file_attributes: u32,
    /// Última modificação (FILETIME) do `$STANDARD_INFORMATION`.
    pub modified: u64,
    /// `$DATA` sem nome: tamanho lógico e alocado (como no cabeçalho do atributo;
    /// use `allocated_on_disk` para descontar trechos esparsos).
    pub logical: u64,
    pub allocated: u64,
    /// Clusters esparsos no runlist do `$DATA` sem nome quando o atributo não
    /// tem a flag de esparso nem de comprimido. Nesse caso o alocado do
    /// cabeçalho os inclui (ex.: `$BadClus:$Bad`, do tamanho do volume).
    pub sparse_clusters: u64,
    /// O `$DATA` sem nome foi encontrado neste registro.
    pub has_data: bool,
    /// Soma dos fluxos alternativos (`$DATA` com nome).
    pub ads_logical: u64,
    pub ads_allocated: u64,
    /// Como `sparse_clusters`, somado nos fluxos alternativos.
    pub ads_sparse_clusters: u64,
    /// Espaço alocado pelo índice de diretório.
    pub index_allocated: u64,
    pub reparse_tag: Option<u32>,
    /// Há `$ATTRIBUTE_LIST`: atributos em registros de extensão.
    pub has_attribute_list: bool,
}

impl Record {
    /// Espaço que o `$DATA` sem nome ocupa no disco, sem trechos esparsos.
    pub fn allocated_on_disk(&self, cluster_size: u64) -> u64 {
        self.allocated
            .saturating_sub(self.sparse_clusters.saturating_mul(cluster_size))
    }

    /// Espaço que os fluxos alternativos ocupam no disco, sem trechos esparsos.
    pub fn ads_allocated_on_disk(&self, cluster_size: u64) -> u64 {
        self.ads_allocated
            .saturating_sub(self.ads_sparse_clusters.saturating_mul(cluster_size))
    }
}

/// Aplica a sequência de atualização (fixups) em todos os setores do registro.
pub fn apply_fixups(buf: &mut [u8], bytes_per_sector: usize) -> Result<(), NtfsError> {
    if bytes_per_sector < 256 || !bytes_per_sector.is_power_of_two() {
        return Err(NtfsError::BadHeader);
    }
    let usa_off = u16_at(buf, 4).ok_or(NtfsError::TooShort)? as usize;
    let usa_count = u16_at(buf, 6).ok_or(NtfsError::TooShort)? as usize;
    if usa_count < 2 || usa_off < 8 || usa_off % 2 != 0 {
        return Err(NtfsError::BadHeader);
    }
    let sectors = usa_count - 1;
    if usa_off + usa_count * 2 > buf.len() || sectors * bytes_per_sector > buf.len() {
        return Err(NtfsError::BadHeader);
    }
    let usn = [buf[usa_off], buf[usa_off + 1]];
    for i in 0..sectors {
        let end = (i + 1) * bytes_per_sector - 2;
        if buf[end..end + 2] != usn {
            return Err(NtfsError::BadFixup);
        }
        let src = usa_off + 2 * (i + 1);
        buf[end] = buf[src];
        buf[end + 1] = buf[src + 1];
    }
    Ok(())
}

struct Attr<'a> {
    typ: u32,
    non_resident: bool,
    name_len: u8,
    flags: u16,
    bytes: &'a [u8],
}

impl<'a> Attr<'a> {
    fn resident_value(&self) -> Result<&'a [u8], NtfsError> {
        let len = u32_at(self.bytes, 16).ok_or(NtfsError::BadAttribute)? as usize;
        let off = u16_at(self.bytes, 20).ok_or(NtfsError::BadAttribute)? as usize;
        slice(self.bytes, off, len).ok_or(NtfsError::BadAttribute)
    }
    fn starting_vcn(&self) -> Option<u64> {
        u64_at(self.bytes, 16)
    }
}

fn attributes(buf: &[u8]) -> Result<impl Iterator<Item = Result<Attr<'_>, NtfsError>>, NtfsError> {
    let first = u16_at(buf, 20).ok_or(NtfsError::TooShort)? as usize;
    let used = (u32_at(buf, 24).ok_or(NtfsError::TooShort)? as usize).min(buf.len());
    if first < 42 || first >= used {
        return Err(NtfsError::BadHeader);
    }
    let mut off = first;
    let mut done = false;
    Ok(std::iter::from_fn(move || {
        if done {
            return None;
        }
        let r = (|| {
            let typ = u32_at(buf, off)
                .filter(|_| off + 4 <= used)
                .ok_or(NtfsError::BadAttribute)?;
            if typ == ATTR_END {
                return Ok(None);
            }
            let len = u32_at(buf, off + 4).ok_or(NtfsError::BadAttribute)? as usize;
            if len < 16 || len % 8 != 0 || off + len > used {
                return Err(NtfsError::BadAttribute);
            }
            let bytes = &buf[off..off + len];
            let a = Attr {
                typ,
                non_resident: bytes[8] != 0,
                name_len: bytes[9],
                flags: u16_at(bytes, 12).ok_or(NtfsError::BadAttribute)?,
                bytes,
            };
            off += len;
            Ok(Some(a))
        })();
        match r {
            Ok(Some(a)) => Some(Ok(a)),
            Ok(None) => {
                done = true;
                None
            }
            Err(e) => {
                done = true;
                Some(Err(e))
            }
        }
    }))
}

/// Interpreta um registro `FILE`. O buffer é alterado: os fixups são aplicados no lugar.
pub fn parse_record(buf: &mut [u8], bytes_per_sector: usize) -> Result<Record, NtfsError> {
    if buf.len() < 48 {
        return Err(NtfsError::TooShort);
    }
    if &buf[0..4] != b"FILE" {
        return Err(NtfsError::BadSignature);
    }
    apply_fixups(buf, bytes_per_sector)?;
    let buf = &*buf;
    let flags = u16_at(buf, 22).ok_or(NtfsError::TooShort)?;
    let base = u64_at(buf, 32).ok_or(NtfsError::TooShort)?;
    let mut r = Record {
        record_number: u32_at(buf, 44).ok_or(NtfsError::TooShort)?,
        sequence: u16_at(buf, 16).ok_or(NtfsError::TooShort)?,
        link_count: u16_at(buf, 18).ok_or(NtfsError::TooShort)?,
        in_use: flags & FLAG_IN_USE != 0,
        is_dir: flags & FLAG_DIRECTORY != 0,
        base: (FileRef(base).record() != 0).then_some(FileRef(base)),
        ..Default::default()
    };
    if !r.in_use {
        return Ok(r);
    }
    for a in attributes(buf)? {
        let a = a?;
        match (a.typ, a.non_resident) {
            (ATTR_STANDARD_INFORMATION, false) => {
                let v = a.resident_value()?;
                if v.len() >= 36 {
                    r.modified = u64_at(v, 8).unwrap_or(0);
                    r.file_attributes = u32_at(v, 32).unwrap_or(0);
                }
            }
            (ATTR_FILE_NAME, false) => {
                let v = a.resident_value()?;
                let parent = u64_at(v, 0).ok_or(NtfsError::BadAttribute)?;
                let n = u8_at(v, 64).ok_or(NtfsError::BadAttribute)? as usize;
                let ns = u8_at(v, 65).ok_or(NtfsError::BadAttribute)?;
                let raw = slice(v, 66, n * 2).ok_or(NtfsError::BadAttribute)?;
                if ns == NAMESPACE_DOS {
                    continue;
                }
                let units: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let (name, raw) = match String::from_utf16(&units) {
                    Ok(s) => (s, None),
                    Err(_) => (String::from_utf16_lossy(&units), Some(units.into())),
                };
                r.names.push(FileName {
                    parent: FileRef(parent),
                    name,
                    namespace: ns,
                    lossy: raw.is_some(),
                    raw,
                });
            }
            (ATTR_DATA, false) => {
                let len = a.resident_value()?.len() as u64;
                if a.name_len == 0 {
                    r.logical = len;
                    r.allocated = 0; // reside dentro do próprio registro da MFT
                    r.has_data = true;
                } else {
                    r.ads_logical = r.ads_logical.saturating_add(len);
                }
            }
            (ATTR_DATA, true) => {
                // Os tamanhos só são válidos no primeiro trecho (VCN inicial 0).
                if a.starting_vcn() != Some(0) {
                    continue;
                }
                let mut alloc = u64_at(a.bytes, 40).ok_or(NtfsError::BadAttribute)?;
                let real = u64_at(a.bytes, 48).ok_or(NtfsError::BadAttribute)?;
                let mut sparse = 0;
                if a.flags & (ATTR_FLAG_COMPRESSED | ATTR_FLAG_SPARSE) != 0 {
                    if let Some(total) = u64_at(a.bytes, 64) {
                        alloc = total;
                    }
                } else {
                    // Sem a flag, o cabeçalho conta trechos esparsos como alocados.
                    sparse = sparse_clusters(&a);
                }
                if a.name_len == 0 {
                    r.logical = real;
                    r.allocated = alloc;
                    r.sparse_clusters = sparse;
                    r.has_data = true;
                } else {
                    r.ads_logical = r.ads_logical.saturating_add(real);
                    r.ads_allocated = r.ads_allocated.saturating_add(alloc);
                    r.ads_sparse_clusters = r.ads_sparse_clusters.saturating_add(sparse);
                }
            }
            (ATTR_INDEX_ALLOCATION, true) => {
                if a.starting_vcn() == Some(0) {
                    r.index_allocated = r
                        .index_allocated
                        .saturating_add(u64_at(a.bytes, 40).ok_or(NtfsError::BadAttribute)?);
                }
            }
            (ATTR_REPARSE_POINT, false) => {
                r.reparse_tag = u32_at(a.resident_value()?, 0);
            }
            (ATTR_REPARSE_POINT, true) => r.reparse_tag = Some(0),
            (ATTR_ATTRIBUTE_LIST, _) => r.has_attribute_list = true,
            _ => {}
        }
    }
    Ok(r)
}

/// Clusters sem LCN (esparsos) no runlist deste trecho do atributo.
/// Um runlist inválido conta 0: o tamanho do cabeçalho continua valendo.
fn sparse_clusters(a: &Attr<'_>) -> u64 {
    let Some(runs) = u16_at(a.bytes, 32)
        .and_then(|off| a.bytes.get(off as usize..))
        .and_then(|rl| crate::runlist::decode_runlist(rl).ok())
    else {
        return 0;
    };
    runs.iter()
        .filter(|r| r.lcn.is_none())
        .fold(0u64, |s, r| s.saturating_add(r.clusters))
}

/// Runlist do `$DATA` sem nome (primeiro trecho). Usado para localizar a
/// própria MFT a partir do registro 0. Espera um buffer com fixups aplicados.
pub fn unnamed_data_runlist(buf: &[u8]) -> Result<Option<&[u8]>, NtfsError> {
    unnamed_data_runlist_at(buf, 0)
}

/// Runlist do trecho do `$DATA` sem nome que começa no VCN `vcn`.
/// Espera um buffer com fixups aplicados.
pub fn unnamed_data_runlist_at(buf: &[u8], vcn: u64) -> Result<Option<&[u8]>, NtfsError> {
    for a in attributes(buf)? {
        let a = a?;
        if a.typ == ATTR_DATA && a.non_resident && a.name_len == 0 && a.starting_vcn() == Some(vcn)
        {
            let off = u16_at(a.bytes, 32).ok_or(NtfsError::BadAttribute)? as usize;
            return a.bytes.get(off..).map(Some).ok_or(NtfsError::BadAttribute);
        }
    }
    Ok(None)
}

/// Valor de um atributo: os bytes, se residente; a runlist e o tamanho real, se não.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AttrValue<'a> {
    Resident(&'a [u8]),
    NonResident { runlist: &'a [u8], size: u64 },
}

/// Valor do `$ATTRIBUTE_LIST` do registro, se houver. Espera fixups aplicados.
pub fn attribute_list_value(buf: &[u8]) -> Result<Option<AttrValue<'_>>, NtfsError> {
    for a in attributes(buf)? {
        let a = a?;
        if a.typ != ATTR_ATTRIBUTE_LIST {
            continue;
        }
        if !a.non_resident {
            return Ok(Some(AttrValue::Resident(a.resident_value()?)));
        }
        if a.starting_vcn() != Some(0) {
            return Err(NtfsError::BadAttribute);
        }
        let off = u16_at(a.bytes, 32).ok_or(NtfsError::BadAttribute)? as usize;
        let size = u64_at(a.bytes, 48).ok_or(NtfsError::BadAttribute)?;
        let runlist = a.bytes.get(off..).ok_or(NtfsError::BadAttribute)?;
        return Ok(Some(AttrValue::NonResident { runlist, size }));
    }
    Ok(None)
}

/// Monta registros sintéticos. Para testes e fuzzing (feature `testutil`);
/// não faz parte da API estável.
#[cfg(any(test, feature = "testutil"))]
#[doc(hidden)]
pub mod testutil {

    pub struct RecordBuilder {
        pub buf: Vec<u8>,
        off: usize,
    }

    impl RecordBuilder {
        pub fn new(size: usize, flags: u16) -> Self {
            let mut buf = vec![0u8; size];
            buf[0..4].copy_from_slice(b"FILE");
            buf[4..6].copy_from_slice(&48u16.to_le_bytes()); // usa_offset
            let sectors = (size / 512) as u16;
            buf[6..8].copy_from_slice(&(sectors + 1).to_le_bytes());
            buf[16..18].copy_from_slice(&1u16.to_le_bytes());
            buf[18..20].copy_from_slice(&1u16.to_le_bytes());
            buf[20..22].copy_from_slice(&56u16.to_le_bytes());
            buf[22..24].copy_from_slice(&flags.to_le_bytes());
            buf[28..32].copy_from_slice(&(size as u32).to_le_bytes());
            buf[44..48].copy_from_slice(&7u32.to_le_bytes());
            let off = (48 + 2 * (sectors as usize + 1)).div_ceil(8) * 8;
            buf[20..22].copy_from_slice(&(off as u16).to_le_bytes());
            Self { buf, off }
        }

        pub fn base(mut self, r: u64) -> Self {
            self.buf[32..40].copy_from_slice(&r.to_le_bytes());
            self
        }

        fn attr(
            mut self,
            typ: u32,
            non_resident: bool,
            name: &str,
            flags: u16,
            body: &[u8],
        ) -> Self {
            let name16: Vec<u8> = name.encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
            let header = match (non_resident, flags & 0x8001 != 0) {
                (true, true) => 72,
                (true, false) => 64,
                _ => 24,
            };
            let name_off = header;
            let body_off = (name_off + name16.len()).div_ceil(8) * 8;
            let len = (body_off + body.len()).div_ceil(8) * 8;
            let o = self.off;
            let b = &mut self.buf;
            b[o..o + 4].copy_from_slice(&typ.to_le_bytes());
            b[o + 4..o + 8].copy_from_slice(&(len as u32).to_le_bytes());
            b[o + 8] = non_resident as u8;
            b[o + 9] = (name16.len() / 2) as u8;
            b[o + 10..o + 12].copy_from_slice(&(name_off as u16).to_le_bytes());
            b[o + 12..o + 14].copy_from_slice(&flags.to_le_bytes());
            b[o + name_off..o + name_off + name16.len()].copy_from_slice(&name16);
            if non_resident {
                b[o + 32..o + 34].copy_from_slice(&(body_off as u16).to_le_bytes());
            } else {
                b[o + 16..o + 20].copy_from_slice(&(body.len() as u32).to_le_bytes());
                b[o + 20..o + 22].copy_from_slice(&(body_off as u16).to_le_bytes());
            }
            b[o + body_off..o + body_off + body.len()].copy_from_slice(body);
            self.off += len;
            self
        }

        pub fn std_info(self, modified: u64, attrs: u32) -> Self {
            let mut v = vec![0u8; 48];
            v[8..16].copy_from_slice(&modified.to_le_bytes());
            v[32..36].copy_from_slice(&attrs.to_le_bytes());
            self.attr(0x10, false, "", 0, &v)
        }

        pub fn file_name(self, parent: u64, name: &str, ns: u8) -> Self {
            let u: Vec<u16> = name.encode_utf16().collect();
            self.file_name_utf16(parent, &u, ns)
        }

        /// `$FILE_NAME` com unidades UTF-16 quaisquer (inclusive inválidas).
        pub fn file_name_utf16(self, parent: u64, u: &[u16], ns: u8) -> Self {
            let mut v = vec![0u8; 66 + u.len() * 2];
            v[0..8].copy_from_slice(&parent.to_le_bytes());
            v[64] = u.len() as u8;
            v[65] = ns;
            for (i, x) in u.iter().enumerate() {
                v[66 + 2 * i..68 + 2 * i].copy_from_slice(&x.to_le_bytes());
            }
            self.attr(0x30, false, "", 0, &v)
        }

        /// `$ATTRIBUTE_LIST` residente com o valor já montado.
        pub fn attribute_list(self, value: &[u8]) -> Self {
            self.attr(0x20, false, "", 0, value)
        }

        pub fn resident_data(self, name: &str, data: &[u8]) -> Self {
            self.attr(0x80, false, name, 0, data)
        }

        #[allow(clippy::too_many_arguments)]
        /// `$DATA` não residente: escreve os campos de tamanho por cima do cabeçalho.
        pub fn nonres(
            mut self,
            typ: u32,
            name: &str,
            flags: u16,
            vcn: u64,
            alloc: u64,
            real: u64,
            compressed: Option<u64>,
            runs: &[u8],
        ) -> Self {
            let o = self.off;
            self = self.attr(typ, true, name, flags, runs);
            let b = &mut self.buf;
            b[o + 16..o + 24].copy_from_slice(&vcn.to_le_bytes());
            b[o + 40..o + 48].copy_from_slice(&alloc.to_le_bytes());
            b[o + 48..o + 56].copy_from_slice(&real.to_le_bytes());
            b[o + 56..o + 64].copy_from_slice(&real.to_le_bytes());
            if let Some(c) = compressed {
                // Atributos comprimidos ou esparsos têm cabeçalho de 72 bytes.
                b[o + 64..o + 72].copy_from_slice(&c.to_le_bytes());
            }
            self
        }

        pub fn reparse(self, tag: u32) -> Self {
            let mut v = vec![0u8; 8];
            v[0..4].copy_from_slice(&tag.to_le_bytes());
            self.attr(0xC0, false, "", 0, &v)
        }

        /// Finaliza: marcador de fim, tamanho usado e proteção por fixups.
        pub fn build(mut self) -> Vec<u8> {
            let o = self.off;
            self.buf[o..o + 4].copy_from_slice(&0xFFFF_FFFFu32.to_le_bytes());
            let used = (o + 8) as u32;
            self.buf[24..28].copy_from_slice(&used.to_le_bytes());
            let usn = [0x34u8, 0x12];
            self.buf[48..50].copy_from_slice(&usn);
            let sectors = self.buf.len() / 512;
            for i in 0..sectors {
                let end = (i + 1) * 512 - 2;
                let (a, b) = (self.buf[end], self.buf[end + 1]);
                self.buf[50 + 2 * i] = a;
                self.buf[51 + 2 * i] = b;
                self.buf[end..end + 2].copy_from_slice(&usn);
            }
            self.buf
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::RecordBuilder;
    use super::*;

    #[test]
    fn parses_regular_file_with_long_and_dos_names() {
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .std_info(133_000_000_000_000_000, crate::attr::HIDDEN)
            .file_name(5 | (5 << 48), "Relatório de jogos.txt", 1)
            .file_name(5 | (5 << 48), "RELAT~1.TXT", NAMESPACE_DOS)
            .nonres(
                ATTR_DATA,
                "",
                0,
                0,
                1_048_576,
                1_000_000,
                None,
                &[0x21, 0xFF, 0x10, 0x00, 0, 0, 0, 0],
            )
            .build();
        // O último byte de cada setor deve ser restaurado pelos fixups.
        let r = parse_record(&mut b, 512).unwrap();
        assert!(r.in_use && !r.is_dir);
        assert_eq!(r.names.len(), 1);
        assert_eq!(r.names[0].name, "Relatório de jogos.txt");
        assert_eq!(r.names[0].parent.record(), 5);
        assert_eq!(r.names[0].parent.sequence(), 5);
        assert_eq!((r.logical, r.allocated), (1_000_000, 1_048_576));
        assert_eq!(r.file_attributes, crate::attr::HIDDEN);
        assert_eq!(r.modified, 133_000_000_000_000_000);
        assert_eq!(r.record_number, 7);
    }

    #[test]
    fn invalid_utf16_name_keeps_raw_units() {
        let bad = [0x61, 0xDC00, 0x62];
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name_utf16(5, &bad, 1)
            .file_name(5, "ok.txt", 1)
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert!(r.names[0].lossy);
        assert_eq!(r.names[0].raw.as_deref(), Some(&bad[..]));
        assert_eq!(r.names[0].name, "a\u{FFFD}b");
        assert!(!r.names[1].lossy && r.names[1].raw.is_none());
    }

    #[test]
    fn resident_data_has_no_allocation_and_ads_is_separate() {
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name(5, "tiny.ini", 3)
            .resident_data("", b"abc")
            .resident_data("Zone.Identifier", b"[ZoneTransfer]\r\nZoneId=3")
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert_eq!((r.logical, r.allocated), (3, 0));
        assert_eq!(r.ads_logical, 24);
    }

    #[test]
    fn hard_links_and_directories() {
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name(100, "a.dll", 1)
            .file_name(200, "a.dll", 1)
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert_eq!(r.names.len(), 2);

        let mut d = RecordBuilder::new(1024, FLAG_IN_USE | FLAG_DIRECTORY)
            .file_name(5, "Pasta", 3)
            .nonres(
                ATTR_INDEX_ALLOCATION,
                "$I30",
                0,
                0,
                8192,
                8192,
                None,
                &[0x11, 0x02, 0x40, 0x00],
            )
            .build();
        let r = parse_record(&mut d, 512).unwrap();
        assert!(r.is_dir);
        assert_eq!(r.index_allocated, 8192);
    }

    #[test]
    fn compressed_uses_total_allocated() {
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name(5, "c.bin", 3)
            .nonres(
                ATTR_DATA,
                "",
                ATTR_FLAG_COMPRESSED,
                0,
                65536,
                60000,
                Some(16384),
                &[],
            )
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert_eq!((r.logical, r.allocated), (60000, 16384));
    }

    /// `$BadClus:$Bad`: o tamanho do volume num único trecho esparso, sem a flag de esparso.
    #[test]
    fn unflagged_sparse_runs_are_not_on_disk() {
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name(5, "$BadClus", 3)
            .resident_data("", b"")
            .nonres(
                ATTR_DATA,
                "$Bad",
                0,
                0,
                1000 * 4096,
                1000 * 4096,
                None,
                &[0x02, 0xE8, 0x03, 0x00],
            )
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert_eq!(r.ads_allocated, 1000 * 4096);
        assert_eq!(r.ads_sparse_clusters, 1000);
        assert_eq!(r.ads_allocated_on_disk(4096), 0);
        assert_eq!(r.allocated_on_disk(4096), 0);

        // Trechos reais e esparsos misturados no `$DATA` sem nome.
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name(5, "misto.bin", 3)
            .nonres(
                ATTR_DATA,
                "",
                0,
                0,
                10 * 4096,
                10 * 4096,
                None,
                &[0x11, 0x04, 0x10, 0x01, 0x06, 0x00],
            )
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert_eq!(r.sparse_clusters, 6);
        assert_eq!(r.allocated_on_disk(4096), 4 * 4096);
    }

    /// Com a flag de esparso, o total alocado do cabeçalho já desconta os trechos esparsos.
    #[test]
    fn flagged_sparse_uses_total_allocated() {
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name(5, "esparso.vhdx", 3)
            .nonres(
                ATTR_DATA,
                "",
                ATTR_FLAG_SPARSE,
                0,
                10 * 4096,
                10 * 4096,
                Some(4 * 4096),
                &[0x11, 0x04, 0x10, 0x01, 0x06, 0x00],
            )
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert_eq!(r.sparse_clusters, 0);
        assert_eq!(r.allocated_on_disk(4096), 4 * 4096);
    }

    #[test]
    fn later_extent_sizes_ignored_and_reparse_and_ext_records() {
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .base(42 | (3 << 48))
            .nonres(
                ATTR_DATA,
                "",
                0,
                500,
                999,
                999,
                None,
                &[0x11, 0x01, 0x01, 0x00],
            )
            .reparse(0xA000_0003)
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert_eq!(r.base.unwrap().record(), 42);
        assert!(!r.has_data);
        assert_eq!(r.reparse_tag, Some(0xA000_0003));
    }

    #[test]
    fn rejects_bad_signature_and_torn_sector() {
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name(5, "x", 3)
            .build();
        let mut baad = b.clone();
        baad[0..4].copy_from_slice(b"BAAD");
        assert_eq!(parse_record(&mut baad, 512), Err(NtfsError::BadSignature));
        b[1022] ^= 0xFF; // setor 2 "rasgado"
        assert_eq!(parse_record(&mut b, 512), Err(NtfsError::BadFixup));
    }

    #[test]
    fn unused_record_is_not_parsed_further() {
        let mut b = RecordBuilder::new(1024, 0)
            .file_name(5, "deleted", 3)
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert!(!r.in_use);
        assert!(r.names.is_empty());
    }

    #[test]
    fn finds_mft_runlist() {
        let runs = [0x31, 0x40, 0x00, 0x00, 0x0C, 0x00, 0x00, 0x00];
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name(5, "$MFT", 3)
            .nonres(ATTR_DATA, "", 0, 0, 0x40 * 4096, 0x40 * 4096, None, &runs)
            .build();
        parse_record(&mut b, 512).unwrap();
        let rl = unnamed_data_runlist(&b).unwrap().unwrap();
        let decoded = crate::decode_runlist(rl).unwrap();
        assert_eq!(
            decoded,
            vec![crate::Run {
                lcn: Some(0x0C0000),
                clusters: 0x40
            }]
        );
    }

    /// Encontrado pelo fuzzing (CI, 12/12/2026): tamanhos enormes em vários
    /// fluxos alternativos estouravam a soma. Agora satura, sem pânico.
    #[test]
    fn huge_stream_sizes_saturate() {
        let big = u64::MAX / 2 + 1;
        let mut b = RecordBuilder::new(1024, FLAG_IN_USE)
            .file_name(5, "x", 3)
            .nonres(ATTR_DATA, "a", 0, 0, big, big, None, &[0x00])
            .nonres(ATTR_DATA, "b", 0, 0, big, big, None, &[0x00])
            .nonres(ATTR_INDEX_ALLOCATION, "$I30", 0, 0, big, big, None, &[0x00])
            .nonres(ATTR_INDEX_ALLOCATION, "$I30", 0, 0, big, big, None, &[0x00])
            .build();
        let r = parse_record(&mut b, 512).unwrap();
        assert_eq!((r.ads_logical, r.ads_allocated), (u64::MAX, u64::MAX));
        assert_eq!(r.index_allocated, u64::MAX);
    }

    /// Entrada exata que o fuzzing (`registro_mutado`) achou: mutações
    /// (deslocamento u16, byte) sobre o modelo do alvo. Não pode haver pânico.
    #[test]
    fn fuzz_crash_registro_mutado_2026_12_12() {
        let mut buf = fuzz_template();
        let data: [u8; 10] = [121, 249, 96, 159, 157, 254, 231, 133, 127, 252];
        for m in data.chunks_exact(3) {
            let off = u16::from_le_bytes([m[0], m[1]]) as usize % buf.len();
            buf[off] = m[2];
        }
        let _ = parse_record(&mut buf, 512);
    }

    /// O modelo do alvo de fuzzing `registro_mutado` (fuzz/) precisa ser válido,
    /// senão as mutações não alcançam os caminhos profundos do parser.
    fn fuzz_template() -> Vec<u8> {
        RecordBuilder::new(1024, FLAG_IN_USE)
            .std_info(133_000_000_000_000_000, 0x40000)
            .file_name(5 | (5 << 48), "Relatório.bin", 1)
            .file_name(5 | (5 << 48), "RELATO~1.BIN", 2)
            .nonres(
                ATTR_DATA,
                "",
                0,
                0,
                10 * 4096,
                40_000,
                None,
                &[0x11, 0x04, 0x10, 0x01, 0x06, 0x00],
            )
            .nonres(
                ATTR_DATA,
                "$Bad",
                0,
                0,
                1000 * 4096,
                1000 * 4096,
                None,
                &[0x02, 0xE8, 0x03, 0x00],
            )
            .nonres(
                ATTR_INDEX_ALLOCATION,
                "$I30",
                0,
                0,
                8192,
                8192,
                None,
                &[0x11, 0x02, 0x40, 0x00],
            )
            .resident_data("Zone.Identifier", b"[ZoneTransfer]")
            .reparse(0xA000_0003)
            .build()
    }

    #[test]
    fn fuzz_template_is_valid() {
        let mut b = fuzz_template();
        let r = parse_record(&mut b, 512).unwrap();
        assert_eq!(r.names.len(), 1);
        assert_eq!(r.allocated_on_disk(4096), 4 * 4096);
        assert_eq!(r.ads_allocated_on_disk(4096), 0);
        assert_eq!(r.index_allocated, 8192);
        assert_eq!(r.reparse_tag, Some(0xA000_0003));
    }

    /// Mutação aleatória de registros válidos: nunca pode haver pânico.
    #[test]
    fn random_mutations_never_panic() {
        let base = RecordBuilder::new(1024, FLAG_IN_USE | FLAG_DIRECTORY)
            .std_info(1, 2)
            .file_name(5, "dir", 3)
            .file_name(5, "D~1", 2)
            .nonres(
                ATTR_INDEX_ALLOCATION,
                "$I30",
                0,
                0,
                4096,
                4096,
                None,
                &[0x11, 0x01, 0x10, 0x00],
            )
            .resident_data("ads", b"xyz")
            .build();
        let mut seed: u64 = 0x9E37_79B9_7F4A_7C15;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for _ in 0..20_000 {
            let mut b = base.clone();
            for _ in 0..(next() % 8 + 1) {
                let i = (next() % b.len() as u64) as usize;
                b[i] = next() as u8;
            }
            let cut = (next() % 1100) as usize;
            b.truncate(cut.max(1));
            let _ = parse_record(&mut b, 512);
            let _ = unnamed_data_runlist(&b);
            let _ = parse_record(&mut b, 4096);
        }
    }
}
