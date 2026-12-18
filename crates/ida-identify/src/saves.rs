//! Saves fora da pasta do jogo (ADR 0006), ligados por nome com regras
//! estritas: melhor deixar de ligar um save do que ligar o errado.
//! - `Saved Games\<jogo>` e `Documentos\My Games\<jogo>`: nome igual ao do
//!   jogo ou ao da pasta dele (só letras e números, sem diferenciar maiúsculas);
//! - `AppData\LocalLow\<empresa>\<jogo>` (padrão do Unity);
//! - `AppData\Local\<projeto>\Saved\SaveGames` (padrão do Unreal), pelo
//!   nome do projeto que a assinatura do motor revela.
//!
//! As pastas de Documentos e de Saved Games vêm do Registro (respeita
//! redirecionamento, ex.: OneDrive).

use std::path::PathBuf;

use crate::{expand, key_of, local_dir, Hive, Sources, View};

const SHELL: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\User Shell Folders";
const SAVED_GAMES: &str = "{4C5C32FF-BB9D-43b0-B5B4-2D72E54EAAA4}";

/// Um jogo, como os provedores o conhecem.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Known {
    pub name: String,
    /// Nome da pasta do jogo (Steam `installdir`, pasta detectada...).
    pub folder: String,
    /// Unreal: nome do projeto.
    pub project: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Save {
    pub game: String,
    pub location: PathBuf,
    /// Como foi ligado ("Saved Games", "My Games"...).
    pub how: &'static str,
}

fn shell_folder(src: &dyn Sources, value: &str) -> Option<PathBuf> {
    src.reg_string(Hive::CurrentUser, View::Native, SHELL, value)
        .ok()
        .flatten()
        .map(|s| expand(src, &s))
        .and_then(|s| local_dir(&s))
}

fn join(base: &std::path::Path, name: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}\\{}",
        base.to_string_lossy().trim_end_matches('\\'),
        name
    ))
}

/// Saves dos jogos `games`.
pub fn find(src: &dyn Sources, games: &[Known]) -> Vec<Save> {
    let profile = src.env("USERPROFILE").and_then(|p| local_dir(&p));
    let mut out = Vec::new();
    // Chaves aceitas de cada jogo: nome e pasta (curtas demais não valem).
    let keys: Vec<(Vec<String>, &Known)> = games
        .iter()
        .map(|g| {
            let mut k = vec![key_of(&g.name), key_of(&g.folder)];
            k.retain(|x| x.len() >= 4);
            k.dedup();
            (k, g)
        })
        .collect();
    let by_name = |dir: &str| {
        let k = key_of(dir);
        keys.iter().find(|(ks, _)| ks.contains(&k)).map(|(_, g)| *g)
    };
    let saved_games =
        shell_folder(src, SAVED_GAMES).or_else(|| profile.as_ref().map(|p| join(p, "Saved Games")));
    let my_games = shell_folder(src, "Personal")
        .or_else(|| profile.as_ref().map(|p| join(p, "Documents")))
        .map(|d| join(&d, "My Games"));
    for (base, how) in [(saved_games, "Saved Games"), (my_games, "My Games")] {
        let Some(base) = base else {
            continue;
        };
        for d in src.list_dir(&base).unwrap_or_default() {
            if let Some(g) = by_name(&d) {
                out.push(Save {
                    game: g.name.clone(),
                    location: join(&base, &d),
                    how,
                });
            }
        }
    }
    if let Some(p) = &profile {
        let low = join(p, r"AppData\LocalLow");
        for company in src.list_dir(&low).unwrap_or_default() {
            let cdir = join(&low, &company);
            for d in src.list_dir(&cdir).unwrap_or_default() {
                if let Some(g) = by_name(&d) {
                    out.push(Save {
                        game: g.name.clone(),
                        location: join(&cdir, &d),
                        how: "AppData\\LocalLow (Unity)",
                    });
                }
            }
        }
    }
    if let Some(local) = src.env("LOCALAPPDATA").and_then(|p| local_dir(&p)) {
        for g in games {
            let Some(project) = &g.project else {
                continue;
            };
            let dir = join(&local, project);
            let saved = join(&dir, "Saved");
            if src
                .list_dir(&saved)
                .unwrap_or_default()
                .iter()
                .any(|n| n.eq_ignore_ascii_case("SaveGames"))
            {
                out.push(Save {
                    game: g.name.clone(),
                    location: dir,
                    how: "AppData\\Local (Unreal)",
                });
            }
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|s| seen.insert(s.location.to_string_lossy().to_lowercase()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Memory, Value};

    fn g(name: &str, folder: &str, project: Option<&str>) -> Known {
        Known {
            name: name.into(),
            folder: folder.into(),
            project: project.map(str::to_owned),
        }
    }

    #[test]
    fn saves_are_linked_strictly() {
        let m = Memory::new()
            .var("USERPROFILE", r"C:\Users\Ana")
            .var("LOCALAPPDATA", r"C:\Users\Ana\AppData\Local")
            .var("OneDrive", r"C:\Users\Ana\OneDrive")
            .key(
                Hive::CurrentUser,
                View::Native,
                SHELL,
                &[("Personal", Value::Text(r"%OneDrive%\Documentos".into()))],
            )
            .file(r"C:\Users\Ana\Saved Games\Witchfire\s.sav", "x")
            .file(r"C:\Users\Ana\Saved Games\Outro Jogo\s.sav", "x")
            .file(
                r"C:\Users\Ana\OneDrive\Documentos\My Games\Skyrim Special Edition\Saves\a.ess",
                "x",
            )
            .file(
                r"C:\Users\Ana\AppData\LocalLow\Estudio\Scam With Your Friends\p.dat",
                "x",
            )
            .file(r"C:\Users\Ana\AppData\LocalLow\Unity\Analytics\x", "x")
            .file(r"C:\Users\Ana\AppData\Local\FSD\Saved\SaveGames\a.sav", "x")
            .file(
                r"C:\Users\Ana\AppData\Local\Witchfire\Saved\Config\c.ini",
                "x",
            );
        let games = [
            g("Witchfire", "Witchfire", Some("Witchfire")),
            g(
                "The Elder Scrolls V: Skyrim Special Edition",
                "Skyrim Special Edition",
                None,
            ),
            g("Scam With Your Friends", "Scam With Your Friends", None),
            g("Deep Rock Galactic", "Deep Rock Galactic", Some("FSD")),
            g("Ana", "x", None),
        ];
        let s = find(&m, &games);
        let got: Vec<(&str, String)> = s
            .iter()
            .map(|x| (x.game.as_str(), x.location.to_string_lossy().into_owned()))
            .collect();
        assert_eq!(
            got,
            [
                (
                    "Witchfire",
                    r"C:\Users\Ana\Saved Games\Witchfire".to_owned()
                ),
                (
                    "The Elder Scrolls V: Skyrim Special Edition",
                    r"C:\Users\Ana\OneDrive\Documentos\My Games\Skyrim Special Edition".to_owned()
                ),
                (
                    "Scam With Your Friends",
                    r"C:\Users\Ana\AppData\LocalLow\Estudio\Scam With Your Friends".to_owned()
                ),
                (
                    "Deep Rock Galactic",
                    r"C:\Users\Ana\AppData\Local\FSD".to_owned()
                ),
            ],
            "Witchfire sem SaveGames em Local não liga; Analytics e Outro Jogo não ligam"
        );
    }
}
