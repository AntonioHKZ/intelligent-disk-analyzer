//! Pacotes de regras baixados (ADR 0005): guardados em `regras\` na pasta de
//! dados, com a assinatura ao lado, conferida **a cada carregamento**. Ficam
//! as 3 versões mais novas; o usuário pode fixar uma (reverter localmente) ou
//! desligar a atualização.
//!
//! Qual pacote vale: o fixado, se existir e conferir; senão o de versão mais
//! alta entre o embutido e os baixados que conferem. Um pacote nunca afrouxa
//! proteção (`ida-rules`), então trocar de pacote só muda explicações e
//! proteções extras.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use ida_rules::sign::{self, Manifest};
use ida_rules::Pack;
use ida_store::DataDir;

/// Manifesto público na Release `regras` do repositório (ADR 0013).
pub const MANIFEST_URL: &str =
    "https://github.com/AntonioHKZ/intelligent-disk-analyzer/releases/download/regras/manifesto.json";

/// Intervalo mínimo entre duas buscas automáticas.
pub const INTERVAL_SECS: u64 = 24 * 3600;

const DIR: &str = "regras";
const SETTINGS: &str = "ajustes.txt";
const KEEP: usize = 3;

fn rel(name: &str) -> PathBuf {
    Path::new(DIR).join(name)
}

fn sig_name(version: u32) -> String {
    format!("regras-{version}.assinatura")
}

/// Ajustes da atualização, em `regras\ajustes.txt` ("chave=valor").
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// Buscar novas versões (ligado por padrão, ADR 0005).
    pub update: bool,
    /// Versão escolhida pelo usuário, em vez da mais nova.
    pub pinned: Option<u32>,
    /// Última busca (segundos desde 1970), com ou sem sucesso.
    pub last_check: u64,
    /// Problema da última busca.
    pub last_error: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            update: true,
            pinned: None,
            last_check: 0,
            last_error: None,
        }
    }
}

pub fn load_settings(data: &DataDir) -> Settings {
    let mut s = Settings::default();
    let Ok(bytes) = data.read(&rel(SETTINGS)) else {
        return s;
    };
    for line in String::from_utf8_lossy(&bytes).lines() {
        match line.split_once('=') {
            Some(("atualizar", v)) => s.update = v != "nao",
            Some(("fixar", v)) => s.pinned = v.parse().ok().filter(|&v| v > 0),
            Some(("ultima", v)) => s.last_check = v.parse().unwrap_or(0),
            Some(("erro", v)) if !v.is_empty() => {
                s.last_error = Some(v.chars().take(200).collect())
            }
            _ => {}
        }
    }
    s
}

pub fn save_settings(data: &DataDir, s: &Settings) -> Result<(), String> {
    let mut t = format!(
        "atualizar={}\nultima={}\n",
        if s.update { "sim" } else { "nao" },
        s.last_check
    );
    if let Some(v) = s.pinned {
        t.push_str(&format!("fixar={v}\n"));
    }
    if let Some(e) = &s.last_error {
        t.push_str(&format!("erro={}\n", e.replace(['\n', '\r'], " ")));
    }
    data.write(&rel(SETTINGS), t.as_bytes())
        .map_err(|e| e.to_string())
}

/// Uma versão guardada na pasta de dados.
#[derive(Clone, Debug)]
pub struct Stored {
    pub version: u32,
    /// O pacote, se a assinatura conferiu; senão, o motivo.
    pub pack: Result<Arc<Pack>, String>,
}

fn version_of(file: &str) -> Option<u32> {
    file.strip_prefix("regras-")?
        .strip_suffix(".toml")?
        .parse()
        .ok()
        .filter(|&v| v > 0)
}

/// Versões guardadas, da mais nova para a mais antiga, todas conferidas.
pub fn stored(data: &DataDir, key: &[u8; 32]) -> Vec<Stored> {
    let mut out: Vec<Stored> = data
        .list(Path::new(DIR))
        .unwrap_or_default()
        .iter()
        .filter_map(|f| version_of(f).map(|v| (v, f)))
        .map(|(version, f)| {
            let pack = (|| {
                let bytes = data.read(&rel(f)).map_err(|e| e.to_string())?;
                let sig = data
                    .read(&rel(&sig_name(version)))
                    .map_err(|_| "assinatura ausente".to_string())?;
                let sig = std::str::from_utf8(&sig)
                    .ok()
                    .and_then(sign::from_hex::<64>)
                    .ok_or("assinatura ilegível")?;
                let p = sign::verify_with(key, &bytes, &sig)?;
                if p.version != version {
                    return Err("versão do pacote diferente do nome do arquivo".into());
                }
                Ok(Arc::new(p))
            })();
            Stored { version, pack }
        })
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.version));
    out
}

/// De onde vem o pacote em uso.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Embedded,
    Downloaded,
}

/// Escolhe o pacote que vale (ver o topo do módulo).
pub fn choose(embedded: &Arc<Pack>, stored: &[Stored], pinned: Option<u32>) -> (Arc<Pack>, Origin) {
    let ok = || stored.iter().filter_map(|s| s.pack.as_ref().ok());
    if let Some(v) = pinned {
        if v == embedded.version {
            return (embedded.clone(), Origin::Embedded);
        }
        if let Some(p) = ok().find(|p| p.version == v) {
            return (p.clone(), Origin::Downloaded);
        }
    }
    match ok().max_by_key(|p| p.version) {
        Some(p) if p.version > embedded.version => (p.clone(), Origin::Downloaded),
        _ => (embedded.clone(), Origin::Embedded),
    }
}

/// Grava uma versão nova já conferida e apaga as que passam de 3.
fn install(data: &DataDir, m: &Manifest, bytes: &[u8]) -> Result<(), String> {
    let err = |e: ida_store::StoreError| e.to_string();
    data.write(&rel(&sign::file_name(m.version)), bytes)
        .map_err(err)?;
    data.write(
        &rel(&sig_name(m.version)),
        sign::to_hex(&m.signature).as_bytes(),
    )
    .map_err(err)?;
    let mut versions: Vec<u32> = data
        .list(Path::new(DIR))
        .unwrap_or_default()
        .iter()
        .filter_map(|f| version_of(f))
        .collect();
    versions.sort_unstable_by(|a, b| b.cmp(a));
    for v in versions.into_iter().skip(KEEP) {
        let _ = data.remove(&rel(&sign::file_name(v)));
        let _ = data.remove(&rel(&sig_name(v)));
    }
    Ok(())
}

/// Resultado de uma busca.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Checked {
    /// Nada mais novo que a versão `0`.
    UpToDate(u32),
    /// Versão nova baixada, conferida e guardada.
    Installed(u32),
}

/// Busca o manifesto e, se houver versão mais nova que todas as conhecidas,
/// baixa o pacote, confere (assinatura, tamanho, versão) e guarda. `fetch`
/// faz o `GET` com limite de tamanho ([`crate::rede::get`] no app).
pub fn check(
    data: &DataDir,
    key: &[u8; 32],
    manifest_url: &str,
    fetch: impl Fn(&str, usize) -> Result<Vec<u8>, String>,
) -> Result<Checked, String> {
    let m = sign::parse_manifest(&fetch(manifest_url, sign::MAX_MANIFEST)?)?;
    let newest = stored(data, key)
        .iter()
        .filter_map(|s| s.pack.as_ref().ok().map(|p| p.version))
        .chain([ida_rules::embedded().version])
        .max()
        .unwrap_or(0);
    if m.version <= newest {
        return Ok(Checked::UpToDate(newest));
    }
    // O pacote fica ao lado do manifesto; o nome já foi validado.
    let base = manifest_url
        .rsplit_once('/')
        .map(|(b, _)| b)
        .ok_or("endereço do manifesto inválido")?;
    let bytes = fetch(&format!("{base}/{}", m.file), m.size)?;
    sign::check_download(key, &m, &bytes)?;
    install(data, &m, &bytes)?;
    Ok(Checked::Installed(m.version))
}
