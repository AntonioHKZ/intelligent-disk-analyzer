//! Atualização do próprio programa (ADR 0017): uma vez por dia, se ligada, lê o
//! anúncio assinado nas Releases do GitHub. Só avisa; baixar e instalar é
//! decisão do usuário. O anúncio fica guardado e é conferido de novo a cada
//! leitura, porque a pasta de dados é gravável pelo usuário. Quem confere o
//! instalador e o inicia é o executor (`ida-exec`).

use std::path::{Path, PathBuf};

use ida_rules::release::{self, Release, Version};
use ida_store::DataDir;

pub const ANNOUNCE_URL: &str =
    "https://github.com/AntonioHKZ/intelligent-disk-analyzer/releases/download/app/atualizacao.json";
pub const INTERVAL_SECS: u64 = 24 * 3600;

const DIR: &str = "atualizacao";
const SETTINGS: &str = "ajustes.txt";
const ANNOUNCEMENT: &str = "anuncio.json";

fn rel(name: &str) -> PathBuf {
    Path::new(DIR).join(name)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    pub check: bool,
    pub last_check: u64,
    pub last_error: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            check: true,
            last_check: 0,
            last_error: None,
        }
    }
}

pub fn load_settings(data: &DataDir) -> Settings {
    let mut s = Settings::default();
    let bytes = data.read(&rel(SETTINGS)).unwrap_or_default();
    for line in String::from_utf8_lossy(&bytes).lines() {
        match line.split_once('=') {
            Some(("procurar", v)) => s.check = v != "nao",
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
    let error = s
        .last_error
        .as_deref()
        .unwrap_or("")
        .replace(['\n', '\r'], " ");
    let t = format!(
        "procurar={}\nultima={}\nerro={error}\n",
        if s.check { "sim" } else { "nao" },
        s.last_check
    );
    data.write(&rel(SETTINGS), t.as_bytes())
        .map_err(|e| e.to_string())
}

/// Versão mais nova já anunciada e guardada, se a assinatura conferir.
pub fn pending(data: &DataDir, key: &[u8; 32], current: Version) -> Option<Release> {
    let r = release::parse_announcement(key, &data.read(&rel(ANNOUNCEMENT)).ok()?).ok()?;
    (r.version > current).then_some(r)
}

/// Busca o anúncio. Guarda-o só se for mais novo que o programa e que o já
/// guardado: um anúncio velho e legítimo não esconde um mais novo.
pub fn check(
    data: &DataDir,
    key: &[u8; 32],
    current: Version,
    url: &str,
    fetch: impl Fn(&str, usize) -> Result<Vec<u8>, String>,
) -> Result<Option<Release>, String> {
    let bytes = fetch(url, release::MAX_ANNOUNCEMENT)?;
    let new = release::parse_announcement(key, &bytes)?;
    let known = pending(data, key, current);
    if new.version > known.as_ref().map_or(current, |k| k.version) {
        data.write(&rel(ANNOUNCEMENT), &bytes)
            .map_err(|e| e.to_string())?;
        return Ok(Some(new));
    }
    if known.is_none() {
        clean(data); // em dia: sobras da instalação anterior saem
    }
    Ok(known)
}

/// Baixa o instalador para a pasta de dados e devolve o caminho. O resumo é
/// conferido pelo executor, na hora de iniciar.
pub fn download(
    data: &DataDir,
    r: &Release,
    url: &str,
    fetch: impl Fn(&str, usize) -> Result<Vec<u8>, String>,
) -> Result<PathBuf, String> {
    let (base, _) = url.rsplit_once('/').ok_or("endereço inválido")?;
    let name = r.file_name();
    let bytes = fetch(&format!("{base}/{name}"), r.size as usize)?;
    if bytes.len() as u64 != r.size {
        return Err("o instalador baixado tem outro tamanho".into());
    }
    clean(data);
    data.write(&rel(&name), &bytes).map_err(|e| e.to_string())?;
    Ok(data.root().join(DIR).join(name))
}

/// Só os nossos dois arquivos ficam: o instalador roda elevado a partir desta
/// pasta, e uma DLL deixada ao lado dele poderia ser carregada.
fn clean(data: &DataDir) {
    for f in data.list(Path::new(DIR)).unwrap_or_default() {
        if f != SETTINGS && f != ANNOUNCEMENT {
            let _ = data.remove(&rel(&f));
        }
    }
}
