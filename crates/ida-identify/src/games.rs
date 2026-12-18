//! Jogos de launchers de confiança alta (Fase 3, etapa 3): Steam, Epic, GOG
//! e Xbox. Só leitura, pela interface `Sources`. Caminhos dos launchers vêm
//! do Registro ou dos próprios arquivos deles, nunca de caminhos fixos.

use std::path::{Path, PathBuf};

use crate::programs::{self, Package};
use crate::{local_dir, vdf, Hive, Sources, View};

/// Maior manifesto lido (os do Steam e da Epic têm poucos KB).
const MAX_MANIFEST: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Launcher {
    Steam,
    Epic,
    Gog,
    Xbox,
    Ea,
    Ubisoft,
    BattleNet,
    Riot,
    Amazon,
    Itch,
}

impl Launcher {
    pub fn name(self) -> &'static str {
        match self {
            Launcher::Steam => "Steam",
            Launcher::Epic => "Epic Games",
            Launcher::Gog => "GOG",
            Launcher::Xbox => "Xbox",
            Launcher::Ea => "EA app",
            Launcher::Ubisoft => "Ubisoft Connect",
            Launcher::BattleNet => "Battle.net",
            Launcher::Riot => "Riot Client",
            Launcher::Amazon => "Amazon Games",
            Launcher::Itch => "itch.io",
        }
    }
}

/// O que o item é para o launcher.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Game,
    /// Aplicativo distribuído pelo launcher (ex.: Unreal Engine na Epic).
    App,
    /// Redistribuíveis usados por vários jogos (Steamworks Common).
    Shared,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Game {
    pub launcher: Launcher,
    /// Identificador no launcher (appid do Steam, AppName da Epic...).
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub location: PathBuf,
    /// Tamanho informado pelo launcher, em bytes.
    pub declared_size: Option<u64>,
    /// Última vez jogado (segundos Unix), quando o launcher informa.
    pub last_played: Option<u64>,
    /// De onde veio (arquivo de manifesto ou chave do Registro).
    pub source: String,
    /// Confiança da fonte (ADR 0006): manifesto oficial é alta; Registro de
    /// launchers de confiança média ou dedução pela desinstalação, média.
    pub confidence: ida_classify::Confidence,
}

/// Pasta que pertence a um jogo fora da pasta dele (mods, caches).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub launcher: Launcher,
    pub game: String,
    pub location: PathBuf,
    /// Cache recriável (shaders, download em andamento) ou conteúdo (mods).
    pub cache: bool,
    pub what: &'static str,
    pub source: String,
}

/// Pasta de biblioteca de um launcher (`steamapps`, `XboxGames`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Library {
    pub launcher: Launcher,
    pub location: PathBuf,
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    pub games: Vec<Game>,
    pub parts: Vec<Part>,
    pub libraries: Vec<Library>,
    /// Problemas encontrados (manifesto ilegível...), para o diagnóstico.
    pub problems: Vec<String>,
}

fn read(src: &dyn Sources, p: &Path) -> Option<Vec<u8>> {
    src.read_file(p, MAX_MANIFEST).ok()
}

/// Nome de pasta simples (sem separadores nem `..`), como o `installdir`.
fn plain_name(s: &str) -> Option<&str> {
    let s = s.trim();
    (!s.is_empty() && s != "." && s != ".." && !s.contains(['\\', '/', ':'])).then_some(s)
}

fn join(base: &Path, name: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}\\{}",
        base.to_string_lossy().trim_end_matches('\\'),
        name
    ))
}

// ---------------------------------------------------------------- Steam

fn steam_root(src: &dyn Sources) -> Option<PathBuf> {
    let reg = |h, v, k: &str, n: &str| src.reg_string(h, v, k, n).ok().flatten();
    reg(
        Hive::CurrentUser,
        View::Native,
        r"Software\Valve\Steam",
        "SteamPath",
    )
    .or_else(|| {
        reg(
            Hive::LocalMachine,
            View::Bits32,
            r"SOFTWARE\Valve\Steam",
            "InstallPath",
        )
    })
    .and_then(|s| local_dir(&s))
}

/// Pastas `steamapps` das bibliotecas do Steam.
fn steam_libraries(src: &dyn Sources, root: &Path, found: &mut Found) -> Vec<PathBuf> {
    let mut libs = vec![join(root, "steamapps")];
    for file in [
        r"steamapps\libraryfolders.vdf",
        r"config\libraryfolders.vdf",
    ] {
        let p = join(root, file);
        let Some(b) = read(src, &p) else {
            continue;
        };
        match vdf::parse(&b) {
            Ok(v) => {
                if let Some(lf) = v.get("libraryfolders") {
                    for (_, e) in lf.entries() {
                        // Formato novo: bloco com "path"; antigo: o caminho direto.
                        let path = e.text("path").map(str::to_owned).or(match e {
                            vdf::Vdf::Text(t) => Some(t.clone()),
                            _ => None,
                        });
                        if let Some(d) = path.as_deref().and_then(local_dir) {
                            libs.push(join(&d, "steamapps"));
                        }
                    }
                }
                break;
            }
            Err(e) => found.problems.push(format!("{}: {e:?}", p.display())),
        }
    }
    let mut seen = std::collections::HashSet::new();
    libs.retain(|l| seen.insert(l.to_string_lossy().to_lowercase()));
    libs
}

fn steam(src: &dyn Sources, found: &mut Found) {
    let Some(root) = steam_root(src) else {
        return;
    };
    for lib in steam_libraries(src, &root, found) {
        let names = src.list_dir(&lib).unwrap_or_default();
        if names.is_empty() {
            continue;
        }
        let lib_src = join(&root, r"steamapps\libraryfolders.vdf")
            .display()
            .to_string();
        found.libraries.push(Library {
            launcher: Launcher::Steam,
            location: lib.clone(),
            source: lib_src,
        });
        for n in names.iter().filter(|n| {
            let l = n.to_ascii_lowercase();
            l.starts_with("appmanifest_") && l.ends_with(".acf")
        }) {
            let p = join(&lib, n);
            let Some(b) = read(src, &p) else {
                continue;
            };
            let v = match vdf::parse(&b) {
                Ok(v) => v,
                Err(e) => {
                    found.problems.push(format!("{}: {e:?}", p.display()));
                    continue;
                }
            };
            let Some(app) = v.get("AppState") else {
                continue;
            };
            let (Some(id), Some(dir)) = (
                app.text("appid"),
                app.text("installdir").and_then(plain_name),
            ) else {
                found
                    .problems
                    .push(format!("{}: sem appid ou installdir válido", p.display()));
                continue;
            };
            let name = app
                .text("name")
                .filter(|s| !s.trim().is_empty())
                .unwrap_or(dir)
                .to_owned();
            let source = p.display().to_string();
            found.games.push(Game {
                launcher: Launcher::Steam,
                id: id.to_owned(),
                kind: if id == "228980" {
                    Kind::Shared
                } else {
                    Kind::Game
                },
                location: join(&lib, &format!(r"common\{dir}")),
                declared_size: app.text("SizeOnDisk").and_then(|s| s.parse().ok()),
                last_played: app
                    .text("LastPlayed")
                    .and_then(|s| s.parse().ok())
                    .filter(|&t| t > 0),
                source: source.clone(),
                name: name.clone(),
                confidence: ida_classify::Confidence::High,
            });
            if plain_name(id).is_some() {
                for (sub, cache, what) in [
                    (r"workshop\content", false, "Conteúdo da Oficina (mods)"),
                    (
                        "shadercache",
                        true,
                        "Cache de shaders (recriado pelo Steam)",
                    ),
                    ("downloading", true, "Download em andamento"),
                ] {
                    found.parts.push(Part {
                        launcher: Launcher::Steam,
                        game: name.clone(),
                        location: join(&lib, &format!(r"{sub}\{id}")),
                        cache,
                        what,
                        source: source.clone(),
                    });
                }
            }
        }
    }
}

// ---------------------------------------------------------------- Epic

fn epic(src: &dyn Sources, found: &mut Found) {
    let dir = src
        .reg_string(
            Hive::LocalMachine,
            View::Bits32,
            r"SOFTWARE\Epic Games\EpicGamesLauncher",
            "AppDataPath",
        )
        .ok()
        .flatten()
        .and_then(|s| local_dir(&s))
        .map(|d| join(&d, "Manifests"))
        .or_else(|| {
            src.env("ProgramData")
                .and_then(|p| local_dir(&p))
                .map(|p| join(&p, r"Epic\EpicGamesLauncher\Data\Manifests"))
        });
    let Some(dir) = dir else {
        return;
    };
    for n in src.list_dir(&dir).unwrap_or_default() {
        if !n.to_ascii_lowercase().ends_with(".item") {
            continue;
        }
        let p = join(&dir, &n);
        let Some(b) = read(src, &p) else {
            continue;
        };
        let v: serde_json::Value = match serde_json::from_slice(&b) {
            Ok(v) => v,
            Err(e) => {
                found.problems.push(format!("{}: {e}", p.display()));
                continue;
            }
        };
        let s = |k: &str| {
            v.get(k)
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|x| !x.is_empty())
        };
        if v.get("bIsIncompleteInstall").and_then(|x| x.as_bool()) == Some(true) {
            continue;
        }
        let Some(loc) = s("InstallLocation").and_then(local_dir) else {
            continue;
        };
        let cats: Vec<&str> = v
            .get("AppCategories")
            .and_then(|x| x.as_array())
            .map(|a| a.iter().filter_map(|c| c.as_str()).collect())
            .unwrap_or_default();
        let game = cats.is_empty() || cats.iter().any(|c| c.eq_ignore_ascii_case("games"));
        found.games.push(Game {
            launcher: Launcher::Epic,
            id: s("AppName").unwrap_or_default().to_owned(),
            name: s("DisplayName")
                .or(s("AppName"))
                .unwrap_or("Jogo da Epic")
                .to_owned(),
            kind: if game { Kind::Game } else { Kind::App },
            location: loc,
            declared_size: v.get("InstallSize").and_then(|x| x.as_u64()),
            last_played: None,
            source: p.display().to_string(),
            confidence: ida_classify::Confidence::High,
        });
    }
}

/// Launcher novo da Epic (`com.epicgames.eglv2`): `installations.jsonl` em
/// `%LOCALAPPDATA%`, um registro JSON por linha (a primeira é um cabeçalho).
/// A mesma instalação aparece várias vezes (incompleta, depois completa); vale
/// a última linha de cada uma. O título vem do cache do catálogo do launcher.
/// Achado nesta máquina: o launcher novo não grava os manifestos clássicos em
/// `ProgramData`, então os jogos dele ficavam sem dono.
fn epic_v2(src: &dyn Sources, found: &mut Found) {
    let Some(base) = src
        .env("LOCALAPPDATA")
        .and_then(|p| local_dir(&p))
        .map(|p| join(&p, "com.epicgames.eglv2"))
    else {
        return;
    };
    let p = join(&base, "installations.jsonl");
    let Some(b) = read(src, &p) else {
        return;
    };
    let catalog: Option<serde_json::Value> =
        read(src, &join(&base, r"cache\prod\catalog-cache.json"))
            .and_then(|b| serde_json::from_slice(&b).ok());
    let title = |item: &str| {
        catalog
            .as_ref()?
            .get("items")?
            .get(item)?
            .get("item")?
            .get("title")?
            .as_str()
            .map(str::trim)
            .filter(|t| !t.is_empty() && t.chars().count() <= 200)
            .map(str::to_owned)
    };
    let mut order: Vec<String> = Vec::new();
    let mut last: std::collections::HashMap<String, serde_json::Value> =
        std::collections::HashMap::new();
    for (i, line) in String::from_utf8_lossy(&b).lines().enumerate() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let v: serde_json::Value = match serde_json::from_str(line) {
            Ok(v) => v,
            Err(e) => {
                found
                    .problems
                    .push(format!("{} linha {}: {e}", p.display(), i + 1));
                continue;
            }
        };
        let Some(id) = v
            .get("installationId")
            .and_then(|x| x.as_str())
            .map(str::to_owned)
        else {
            continue; // cabeçalho ou linha de outro tipo
        };
        if !last.contains_key(&id) {
            order.push(id.clone());
        }
        last.insert(id, v);
    }
    for id in order {
        let v = &last[&id];
        let s = |k: &str| {
            v.get(k)
                .and_then(|x| x.as_str())
                .map(str::trim)
                .filter(|x| !x.is_empty())
        };
        if v.get("complete").and_then(|x| x.as_bool()) != Some(true) {
            continue;
        }
        if s("platform").is_some_and(|p| !p.eq_ignore_ascii_case("Windows")) {
            continue;
        }
        let Some(loc) = s("dir").and_then(local_dir) else {
            continue;
        };
        // Toda instalação da Epic tem a pasta `.egstore`: com ela, a fonte confere.
        let confere = src
            .list_dir(&loc)
            .unwrap_or_default()
            .iter()
            .any(|n| n.eq_ignore_ascii_case(".egstore"));
        let item = s("itemId").unwrap_or_default();
        // Último pedaço do caminho, separado à mão: no Linux (CI), `Path` não
        // entende `\` como separador.
        let name = title(item).unwrap_or_else(|| {
            loc.to_string_lossy()
                .rsplit('\\')
                .find(|p| !p.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| "Jogo da Epic".into())
        });
        // O Unreal Engine e outras ferramentas usam o namespace "ue".
        let app = s("namespace") == Some("ue");
        found.games.push(Game {
            launcher: Launcher::Epic,
            id: item.to_owned(),
            name,
            kind: if app { Kind::App } else { Kind::Game },
            location: loc,
            // O `installSize` dos resumos inclui componentes opcionais (um jogo
            // medido declarava 166 GB para 33 GB instalados): não serve de referência.
            declared_size: None,
            last_played: None,
            source: p.display().to_string(),
            confidence: if confere {
                ida_classify::Confidence::High
            } else {
                ida_classify::Confidence::Medium
            },
        });
    }
}

// ---------------------------------------------------------------- GOG

fn gog(src: &dyn Sources, found: &mut Found) {
    for view in [View::Bits32, View::Native] {
        let base = r"SOFTWARE\GOG.com\Games";
        for id in src
            .reg_subkeys(Hive::LocalMachine, view, base)
            .unwrap_or_default()
        {
            let key = format!(r"{base}\{id}");
            let t = |n: &str| {
                src.reg_string(Hive::LocalMachine, view, &key, n)
                    .ok()
                    .flatten()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            };
            // DLC aponta para o jogo principal e fica na mesma pasta.
            if t("dependsOn").is_some() {
                continue;
            }
            let Some(loc) = t("path").and_then(|p| local_dir(&p)) else {
                continue;
            };
            if found
                .games
                .iter()
                .any(|g| g.launcher == Launcher::Gog && g.id == id)
            {
                continue;
            }
            found.games.push(Game {
                launcher: Launcher::Gog,
                name: t("gameName").unwrap_or_else(|| id.clone()),
                id,
                kind: Kind::Game,
                location: loc,
                declared_size: None,
                last_played: None,
                source: format!(r"HKLM\{key}"),
                confidence: ida_classify::Confidence::High,
            });
        }
    }
}

// ---------------------------------------------------------------- Xbox

/// Pastas declaradas num arquivo `.GamingRoot` (relativas à unidade).
/// Formato: `RGBX`, um `u32`, depois nomes UTF-16LE terminados em zero.
pub fn parse_gaming_root(b: &[u8]) -> Option<Vec<String>> {
    if b.len() < 8 || b.len() > 64 * 1024 || &b[..4] != b"RGBX" {
        return None;
    }
    let units: Vec<u16> = b[8..]
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .collect();
    let out: Vec<String> = units
        .split(|&u| u == 0)
        .map(String::from_utf16_lossy)
        .map(|s| s.trim().trim_matches('\\').to_owned())
        .filter(|s| !s.is_empty() && !s.contains(':') && !s.split('\\').any(|p| p == ".."))
        .take(16)
        .collect();
    Some(out)
}

fn xbox(src: &dyn Sources, pkgs: &[Package], found: &mut Found) {
    for letter in b'A'..=b'Z' {
        let drive = format!("{}:", letter as char);
        let p = PathBuf::from(format!(r"{drive}\.GamingRoot"));
        let Ok(b) = src.read_file(&p, 64 * 1024) else {
            continue;
        };
        let Some(dirs) = parse_gaming_root(&b) else {
            found
                .problems
                .push(format!("{}: formato desconhecido", p.display()));
            continue;
        };
        for rel in dirs {
            let lib = PathBuf::from(format!(r"{drive}\{rel}"));
            found.libraries.push(Library {
                launcher: Launcher::Xbox,
                location: lib.clone(),
                source: p.display().to_string(),
            });
            let prefix = format!("{}\\", lib.to_string_lossy().to_lowercase());
            for game in src.list_dir(&lib).unwrap_or_default() {
                let Some(dir) = plain_name(&game) else {
                    continue;
                };
                let loc = join(&lib, dir);
                let lower = format!("{}\\", loc.to_string_lossy().to_lowercase());
                // Nome do pacote MSIX instalado ali, se houver.
                let pkg = pkgs.iter().find(|k| {
                    let r = format!("{}\\", k.root.to_string_lossy().to_lowercase());
                    r.starts_with(&lower) && lower.starts_with(&prefix)
                });
                found.games.push(Game {
                    launcher: Launcher::Xbox,
                    id: pkg.map(|k| k.full_name.clone()).unwrap_or_default(),
                    name: pkg
                        .map(|k| k.name.clone())
                        .unwrap_or_else(|| dir.to_owned()),
                    kind: Kind::Game,
                    location: loc,
                    declared_size: None,
                    last_played: None,
                    source: pkg
                        .map(|k| k.key.clone())
                        .unwrap_or_else(|| p.display().to_string()),
                    confidence: ida_classify::Confidence::High,
                });
            }
        }
    }
}

// ---------------------------------------------------------------- Riot

/// Pares `chave: valor` do nível de cima de um YAML simples (o que a Riot
/// grava em `*.product_settings.yaml`). Linhas recuadas e listas são ignoradas.
pub fn yaml_top(text: &str) -> Vec<(String, String)> {
    text.lines()
        .take(100_000)
        .filter(|l| !l.starts_with([' ', '\t', '-', '#']))
        .filter_map(|l| {
            let (k, v) = l.split_once(':')?;
            let v = v.trim();
            let v = v
                .strip_prefix('"')
                .and_then(|x| x.strip_suffix('"'))
                .unwrap_or(v);
            (!k.trim().is_empty()).then(|| (k.trim().to_owned(), v.to_owned()))
        })
        .collect()
}

/// Pasta do jogo: sobe uma pasta quando a instalação fica numa subpasta da
/// versão (`VALORANT\live`, `Teamfight Tactics\Live`).
fn without_patchline(p: PathBuf) -> PathBuf {
    let s = p.to_string_lossy().into_owned();
    let last = s.rsplit('\\').next().unwrap_or("").to_ascii_lowercase();
    if ["live", "pbe", "beta"].contains(&last.as_str()) {
        if let Some(parent) = s.rfind('\\').map(|i| &s[..i]).and_then(local_dir) {
            return parent;
        }
    }
    p
}

fn riot(src: &dyn Sources, found: &mut Found) {
    let Some(meta) = src
        .env("ProgramData")
        .and_then(|p| local_dir(&p))
        .map(|p| join(&p, r"Riot Games\Metadata"))
    else {
        return;
    };
    let mut roots = Vec::new();
    for dir in src.list_dir(&meta).unwrap_or_default() {
        // "produto.versão"; pastas com mais partes (ex.: dados de patch) repetem o jogo.
        let Some(dir) = plain_name(&dir) else {
            continue;
        };
        if dir.matches('.').count() > 1 {
            continue;
        }
        let file = join(&join(&meta, dir), &format!("{dir}.product_settings.yaml"));
        let Some(b) = read(src, &file) else {
            continue;
        };
        let kv = yaml_top(&String::from_utf8_lossy(&b));
        let get = |k: &str| kv.iter().find(|(x, _)| x == k).map(|(_, v)| v.as_str());
        let Some(loc) = get("product_install_full_path").and_then(local_dir) else {
            continue;
        };
        if let Some(r) = get("product_install_root").and_then(local_dir) {
            roots.push((r, file.display().to_string()));
        }
        let product = dir.split('.').next().unwrap_or(dir);
        let client = product.eq_ignore_ascii_case("riot client")
            || product.eq_ignore_ascii_case("riot_client");
        let name = get("shortcut_name")
            .map(|n| n.trim_end_matches(".lnk").trim().to_owned())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| match product {
                "league_of_legends" => "League of Legends".into(),
                "valorant" => "VALORANT".into(),
                "teamfighttactics" => "Teamfight Tactics".into(),
                "bacon" => "Legends of Runeterra".into(),
                other => other.replace('_', " "),
            });
        found.games.push(Game {
            launcher: Launcher::Riot,
            id: dir.to_owned(),
            name,
            kind: if client { Kind::App } else { Kind::Game },
            location: without_patchline(loc),
            declared_size: None,
            last_played: None,
            source: file.display().to_string(),
            confidence: ida_classify::Confidence::High,
        });
    }
    roots.sort();
    roots.dedup_by(|a, b| a.0 == b.0);
    for (r, source) in roots {
        found.libraries.push(Library {
            launcher: Launcher::Riot,
            location: r,
            source,
        });
    }
}

// ------------------------------------------- Ubisoft e EA (confiança média)

fn ubisoft(src: &dyn Sources, found: &mut Found) {
    let base = r"SOFTWARE\Ubisoft\Launcher\Installs";
    for id in src
        .reg_subkeys(Hive::LocalMachine, View::Bits32, base)
        .unwrap_or_default()
    {
        let key = format!(r"{base}\{id}");
        let Some(loc) = src
            .reg_string(Hive::LocalMachine, View::Bits32, &key, "InstallDir")
            .ok()
            .flatten()
            .and_then(|s| local_dir(&s))
        else {
            continue;
        };
        // O nome fica na entrada de desinstalação que o Ubisoft Connect cria.
        let name = src
            .reg_string(
                Hive::LocalMachine,
                View::Bits32,
                &format!(r"{}\Uplay Install {id}", programs::UNINSTALL_KEY),
                "DisplayName",
            )
            .ok()
            .flatten()
            .filter(|n| !n.trim().is_empty())
            .unwrap_or_else(|| last_name(&loc));
        found.games.push(Game {
            launcher: Launcher::Ubisoft,
            id,
            name,
            kind: Kind::Game,
            location: loc,
            declared_size: None,
            last_played: None,
            source: format!(r"HKLM\WOW6432Node\{key}"),
            confidence: ida_classify::Confidence::Medium,
        });
    }
}

fn last_name(p: &Path) -> String {
    p.to_string_lossy()
        .rsplit('\\')
        .next()
        .unwrap_or_default()
        .to_owned()
}

fn ea(src: &dyn Sources, found: &mut Found) {
    let base = r"SOFTWARE\EA Games";
    for sub in src
        .reg_subkeys(Hive::LocalMachine, View::Bits32, base)
        .unwrap_or_default()
    {
        let key = format!(r"{base}\{sub}");
        let t = |n: &str| {
            src.reg_string(Hive::LocalMachine, View::Bits32, &key, n)
                .ok()
                .flatten()
                .filter(|s| !s.trim().is_empty())
        };
        let Some(loc) = t("Install Dir")
            .or_else(|| t("InstallDir"))
            .and_then(|s| local_dir(&s))
        else {
            continue;
        };
        found.games.push(Game {
            launcher: Launcher::Ea,
            id: sub.clone(),
            name: t("DisplayName").unwrap_or(sub),
            kind: Kind::Game,
            location: loc,
            declared_size: None,
            last_played: None,
            source: format!(r"HKLM\WOW6432Node\{key}"),
            confidence: ida_classify::Confidence::Medium,
        });
    }
}

// ------------------- Battle.net e Amazon (pela desinstalação, confiança média)

fn from_uninstall(progs: &[programs::Program], found: &mut Found) {
    for p in progs {
        let Some(loc) = p.location.clone() else {
            continue;
        };
        let publisher = p.publisher.as_deref().unwrap_or("").to_ascii_lowercase();
        let (launcher, kind) = if publisher.contains("blizzard") {
            let launcher_itself = p.name.to_ascii_lowercase().contains("battle.net");
            (
                Launcher::BattleNet,
                if launcher_itself {
                    Kind::App
                } else {
                    Kind::Game
                },
            )
        } else if p
            .uninstaller
            .to_ascii_lowercase()
            .contains("amazon game remover")
        {
            (Launcher::Amazon, Kind::Game)
        } else if publisher.contains("gog.com") && !p.name.to_ascii_lowercase().contains("galaxy") {
            // Instalador offline da GOG (sem o GOG Galaxy).
            (Launcher::Gog, Kind::Game)
        } else {
            continue;
        };
        found.games.push(Game {
            launcher,
            id: String::new(),
            name: p.name.clone(),
            kind,
            location: loc,
            declared_size: p.estimated,
            last_played: None,
            source: p.key.clone(),
            confidence: ida_classify::Confidence::Medium,
        });
    }
}

// ---------------------------------------------------------------- itch.io

fn itch(src: &dyn Sources, found: &mut Found) {
    let Some(apps) = src
        .env("APPDATA")
        .and_then(|p| local_dir(&p))
        .map(|p| join(&p, r"itch\apps"))
    else {
        return;
    };
    let games = src.list_dir(&apps).unwrap_or_default();
    if games.is_empty() {
        return;
    }
    found.libraries.push(Library {
        launcher: Launcher::Itch,
        location: apps.clone(),
        source: format!("pasta padrão do itch: {}", apps.display()),
    });
    for g in games {
        let Some(dir) = plain_name(&g) else {
            continue;
        };
        found.games.push(Game {
            launcher: Launcher::Itch,
            id: dir.to_owned(),
            name: dir.to_owned(),
            kind: Kind::Game,
            location: join(&apps, dir),
            declared_size: None,
            last_played: None,
            source: format!("pasta padrão do itch: {}", apps.display()),
            confidence: ida_classify::Confidence::Medium,
        });
    }
}

/// Todos os jogos dos launchers suportados.
pub fn find(src: &dyn Sources) -> Found {
    let mut found = Found::default();
    steam(src, &mut found);
    epic(src, &mut found);
    epic_v2(src, &mut found);
    gog(src, &mut found);
    xbox(src, &programs::packages(src), &mut found);
    riot(src, &mut found);
    ubisoft(src, &mut found);
    ea(src, &mut found);
    from_uninstall(&programs::installed(src).0, &mut found);
    itch(src, &mut found);
    // Um jogo visto por duas fontes (ex.: Ubisoft no Registro e na
    // desinstalação) fica uma vez só: a primeira, de maior confiança.
    let mut seen = std::collections::HashSet::new();
    found
        .games
        .retain(|g| seen.insert(g.location.to_string_lossy().to_lowercase()));
    found
}

#[cfg(test)]
mod tests;
