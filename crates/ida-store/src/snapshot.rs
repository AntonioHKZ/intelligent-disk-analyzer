//! Snapshots do índice na pasta de dados.
//!
//! Arquivo `snapshots/<volume>/<AAAAMMDD-HHMMSS>-<backend>.idasnap`:
//! ```text
//! "IDASNAP1"
//! u32 bytes de metadados, metadados em UTF-8 ("chave=valor" por linha)
//! índice no formato de `ida_index::Index::encode` (com sua própria soma)
//! ```
//! Chaves desconhecidas nos metadados são ignoradas na leitura, para que
//! versões futuras possam acrescentar informação.

use std::path::{Path, PathBuf};

use ida_index::Index;

use crate::{validate, DataDir, StoreError};

const MAGIC: &[u8; 8] = b"IDASNAP1";
const EXT: &str = "idasnap";

/// O que identifica um snapshot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnapshotMeta {
    /// Nome da raiz analisada (ex.: `C:` ou `D:\Jogos`).
    pub root: String,
    /// Backend que produziu o índice (`mft`, `win-api`...).
    pub backend: String,
    pub filesystem: Option<String>,
    /// Segundos Unix (UTC) do fim da análise.
    pub created_unix: u64,
    /// Posição do USN Journal na análise (identificador, próximo USN), para
    /// saber depois o que mudou desde este snapshot.
    pub usn: Option<(u64, i64)>,
}

impl SnapshotMeta {
    fn to_text(&self) -> String {
        let mut s = format!(
            "raiz={}\nbackend={}\ncriado_unix={}\n",
            one_line(&self.root),
            one_line(&self.backend),
            self.created_unix
        );
        if let Some(f) = &self.filesystem {
            s.push_str(&format!("sistema_arquivos={}\n", one_line(f)));
        }
        if let Some((id, next)) = self.usn {
            s.push_str(&format!("usn_diario={id}\nusn_proximo={next}\n"));
        }
        s
    }

    fn from_text(t: &str) -> Result<Self, StoreError> {
        let (mut root, mut backend, mut fs, mut created) = (None, None, None, None);
        let (mut usn_id, mut usn_next) = (None, None);
        for line in t.lines() {
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            match k {
                "raiz" => root = Some(v.to_owned()),
                "backend" => backend = Some(v.to_owned()),
                "sistema_arquivos" => fs = Some(v.to_owned()),
                "criado_unix" => created = v.parse().ok(),
                "usn_diario" => usn_id = v.parse().ok(),
                "usn_proximo" => usn_next = v.parse().ok(),
                _ => {}
            }
        }
        let missing = |k: &str| StoreError::Invalid(format!("metadado ausente: {k}"));
        Ok(SnapshotMeta {
            root: root.ok_or_else(|| missing("raiz"))?,
            backend: backend.ok_or_else(|| missing("backend"))?,
            filesystem: fs,
            created_unix: created.ok_or_else(|| missing("criado_unix"))?,
            usn: usn_id.zip(usn_next),
        })
    }
}

fn one_line(s: &str) -> String {
    s.replace(['\n', '\r'], " ")
}

/// Nome de pasta seguro para uma raiz: `C:` vira `C`, `D:\Jogos` vira `D_Jogos`.
pub fn volume_key(root: &str) -> String {
    let t = root.trim_end_matches(['\\', '/', ':']);
    let mut k: String = t
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    if k.is_empty() {
        k = "raiz".into();
    }
    if validate(Path::new(&k)).is_err() {
        k.insert(0, '_'); // nome reservado do Windows (CON, NUL...)
    }
    k
}

/// Data e hora UTC `AAAAMMDD-HHMMSS` de segundos Unix (calendário civil).
fn stamp(unix: u64) -> String {
    let days = (unix / 86_400) as i64;
    let secs = unix % 86_400;
    // Algoritmo de dias para data civil (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}{m:02}{d:02}-{:02}{:02}{:02}",
        secs / 3600,
        secs / 60 % 60,
        secs % 60
    )
}

/// Grava o snapshot e devolve o caminho relativo à pasta de dados.
pub fn save(dir: &DataDir, meta: &SnapshotMeta, index: &Index) -> Result<PathBuf, StoreError> {
    write(dir, meta, &encode(meta, index))
}

/// Bytes do arquivo de snapshot (para codificar sob uma trava e gravar fora dela).
pub fn encode(meta: &SnapshotMeta, index: &Index) -> Vec<u8> {
    let text = meta.to_text();
    let body = index.encode();
    let mut out = Vec::with_capacity(12 + text.len() + body.len());
    out.extend_from_slice(MAGIC);
    out.extend_from_slice(&(text.len() as u32).to_le_bytes());
    out.extend_from_slice(text.as_bytes());
    out.extend_from_slice(&body);
    out
}

/// Grava bytes de `encode` no lugar do snapshot de `meta`.
pub fn write(dir: &DataDir, meta: &SnapshotMeta, bytes: &[u8]) -> Result<PathBuf, StoreError> {
    let rel = Path::new("snapshots")
        .join(volume_key(&meta.root))
        .join(format!(
            "{}-{}.{EXT}",
            stamp(meta.created_unix),
            volume_key(&meta.backend)
        ));
    dir.write(&rel, bytes)?;
    Ok(rel)
}

/// Data (segundos Unix, UTC) gravada no nome de um snapshot, sem lê-lo.
pub fn created_from_name(rel: &Path) -> Option<u64> {
    let name = rel.file_name()?.to_str()?;
    let (d, rest) = name.split_once('-')?;
    let t = rest.get(..6)?;
    if d.len() != 8 || !d.bytes().chain(t.bytes()).all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = |s: &str| s.parse::<i64>().ok();
    let (y, m, day) = (n(&d[..4])?, n(&d[4..6])?, n(&d[6..8])?);
    let (hh, mm, ss) = (n(&t[..2])?, n(&t[2..4])?, n(&t[4..6])?);
    if !(1..=12).contains(&m) || !(1..=31).contains(&day) || hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    // Dias desde 1970-01-01 (Howard Hinnant, o inverso de `stamp`).
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    u64::try_from(days * 86_400 + hh * 3600 + mm * 60 + ss).ok()
}

/// Apaga os snapshots mais antigos de `root`, mantendo os `keep` mais novos.
pub fn prune(dir: &DataDir, root: &str, keep: usize) -> Result<usize, StoreError> {
    let all = list(dir, root)?;
    let old = all.len().saturating_sub(keep);
    for rel in &all[..old] {
        dir.remove(rel)?;
    }
    Ok(old)
}

/// Lê um snapshot, validando o cabeçalho e o índice.
pub fn load(dir: &DataDir, rel: &Path) -> Result<(SnapshotMeta, Index), StoreError> {
    decode(&dir.read(rel)?)
}

/// Interpreta os bytes de um arquivo de snapshot.
pub fn decode(b: &[u8]) -> Result<(SnapshotMeta, Index), StoreError> {
    let bad = |m: &str| StoreError::Invalid(m.to_owned());
    if b.len() < 12 || &b[..8] != MAGIC {
        return Err(bad("não é um snapshot do IDA"));
    }
    let n = u32::from_le_bytes(b[8..12].try_into().unwrap()) as usize;
    let text = b
        .get(12..12usize.saturating_add(n))
        .ok_or_else(|| bad("metadados truncados"))?;
    let text = std::str::from_utf8(text).map_err(|_| bad("metadados com UTF-8 inválido"))?;
    let meta = SnapshotMeta::from_text(text)?;
    let index = Index::decode(&b[12 + n..]).map_err(|e| StoreError::Invalid(e.to_string()))?;
    Ok((meta, index))
}

/// Snapshots de uma raiz, do mais antigo ao mais recente.
pub fn list(dir: &DataDir, root: &str) -> Result<Vec<PathBuf>, StoreError> {
    let folder = Path::new("snapshots").join(volume_key(root));
    Ok(dir
        .list(&folder)?
        .into_iter()
        .filter(|n| n.ends_with(&format!(".{EXT}")))
        .map(|n| folder.join(n))
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_and_keys() {
        assert_eq!(stamp(0), "19700101-000000");
        assert_eq!(stamp(1_765_512_000), "20251212-040000");
        assert_eq!(stamp(951_782_400), "20000229-000000"); // ano bissexto
        for t in [0, 951_782_400, 1_765_512_000, 1_797_126_754] {
            let name = format!("{}-win-api.idasnap", stamp(t));
            assert_eq!(created_from_name(Path::new(&name)), Some(t), "{name}");
        }
        assert_eq!(
            created_from_name(Path::new("20251312-000000-x.idasnap")),
            None
        );
        assert_eq!(created_from_name(Path::new("lixo.idasnap")), None);
        assert_eq!(volume_key("C:"), "C");
        assert_eq!(volume_key(r"C:\"), "C");
        assert_eq!(volume_key(r"D:\Jogos\Steam"), "D__Jogos_Steam");
        assert_eq!(volume_key("CON"), "_CON");
        assert_eq!(volume_key(""), "raiz");
        assert!(validate(Path::new(&volume_key("a:b*c?.d "))).is_ok());
    }

    #[test]
    fn meta_round_trip_ignores_unknown_keys() {
        let m = SnapshotMeta {
            root: "C:".into(),
            backend: "mft".into(),
            filesystem: Some("NTFS".into()),
            created_unix: 42,
            usn: Some((133_000_000_000, 9_876_543)),
        };
        let t = format!("{}futura=chave nova\n", m.to_text());
        assert_eq!(SnapshotMeta::from_text(&t).unwrap(), m);
        assert!(SnapshotMeta::from_text("raiz=C:\n").is_err());
    }
}
