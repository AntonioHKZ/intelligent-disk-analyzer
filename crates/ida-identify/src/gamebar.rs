//! Jogos que o Windows reconheceu (Game Bar, `GameConfigStore`), ADR 0006:
//! confiança média. Validado nesta máquina: as 16 entradas com executável
//! eram jogos. Só vale se o executável ainda existir (sobras de jogos
//! desinstalados ficam no Registro).

use std::path::PathBuf;

use crate::programs::broad;
use crate::{local_dir, Hive, Sources, View};

const STORE: &str = r"System\GameConfigStore\Children";

/// Pastas de binários que não são a pasta do jogo.
const BINARY_DIRS: &[&str] = &[
    "win64", "win32", "x64", "x86", "binaries", "bin", "bin64", "bin32", "engine", "game", "client",
];

/// Pastas que agrupam jogos (nunca são "a pasta do jogo").
const CONTAINERS: &[&str] = &["common", "steamapps", "games", "xboxgames", "versions"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recognized {
    pub exe: PathBuf,
    /// Pasta do jogo deduzida do executável.
    pub root: PathBuf,
    pub source: String,
}

fn split(p: &str) -> Vec<String> {
    p.split('\\')
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}

fn joined(parts: &[String]) -> String {
    let s = parts.join("\\");
    if parts.len() == 1 {
        format!("{s}\\")
    } else {
        s
    }
}

fn container(name: &str) -> bool {
    CONTAINERS.iter().any(|c| c.eq_ignore_ascii_case(name))
}

/// Pasta do jogo a partir do executável.
pub fn root_from_exe(src: &dyn Sources, exe: &str) -> Option<PathBuf> {
    let exe = local_dir(exe)?;
    let mut parts = split(&exe.to_string_lossy());
    parts.pop(); // o .exe
                 // Sobe as pastas de binários (no máximo 4 níveis).
    for _ in 0..4 {
        let last = parts.last()?.to_ascii_lowercase();
        if parts.len() > 2 && BINARY_DIRS.contains(&last.as_str()) {
            parts.pop();
        } else {
            break;
        }
    }
    // Roblox e afins: ...\Jogo\Versions\version-x\
    if parts.len() > 3 && parts[parts.len() - 2].eq_ignore_ascii_case("versions") {
        parts.truncate(parts.len() - 2);
    }
    // Unreal: ...\Jogo\Projeto\ com ...\Jogo\Engine ao lado.
    if parts.len() > 2 {
        let parent = PathBuf::from(joined(&parts[..parts.len() - 1]));
        let siblings = src.list_dir(&parent).unwrap_or_default();
        if siblings.iter().any(|s| s.eq_ignore_ascii_case("Engine")) {
            parts.pop();
        }
    }
    let root = PathBuf::from(joined(&parts));
    let last = parts.last()?;
    (parts.len() >= 2 && !broad(&root) && !container(last)).then_some(root)
}

/// Executáveis que o Windows reconheceu como jogo e que ainda existem.
pub fn recognized(src: &dyn Sources) -> Vec<Recognized> {
    let mut out: Vec<Recognized> = Vec::new();
    for id in src
        .reg_subkeys(Hive::CurrentUser, View::Native, STORE)
        .unwrap_or_default()
    {
        let key = format!(r"{STORE}\{id}");
        let Some(exe) = src
            .reg_string(Hive::CurrentUser, View::Native, &key, "MatchedExeFullPath")
            .ok()
            .flatten()
        else {
            continue;
        };
        let Some(path) = local_dir(&exe) else {
            continue;
        };
        // O executável ainda existe?
        let s = path.to_string_lossy();
        let Some((dir, name)) = s.rsplit_once('\\') else {
            continue;
        };
        let exists = src
            .list_dir(&PathBuf::from(dir))
            .unwrap_or_default()
            .iter()
            .any(|n| n.eq_ignore_ascii_case(name));
        if !exists {
            continue;
        }
        let Some(root) = root_from_exe(src, &exe) else {
            continue;
        };
        let key_root = root.to_string_lossy().to_lowercase();
        if out
            .iter()
            .any(|r| r.root.to_string_lossy().to_lowercase() == key_root)
        {
            continue;
        }
        out.push(Recognized {
            exe: path,
            root,
            source: format!(r"HKCU\{key} → MatchedExeFullPath"),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Memory, Value};

    fn root(m: &Memory, exe: &str) -> Option<String> {
        root_from_exe(m, exe).map(|p| p.to_string_lossy().into_owned())
    }

    #[test]
    fn game_folder_from_the_executable() {
        let m = Memory::new()
            .file(r"C:\Lib\common\Witchfire\Engine\Binaries\x.dll", "x")
            .file(
                r"C:\Lib\common\Witchfire\Witchfire\Binaries\Win64\W.exe",
                "x",
            );
        let cases = [
            (
                r"C:\Lib\common\Witchfire\Witchfire\Binaries\Win64\W.exe",
                Some(r"C:\Lib\common\Witchfire"),
            ),
            (
                r"C:\Lib\common\Baldurs Gate 3\bin\bg3.exe",
                Some(r"C:\Lib\common\Baldurs Gate 3"),
            ),
            (
                r"C:\Riot Games\League of Legends\Game\League of Legends.exe",
                Some(r"C:\Riot Games\League of Legends"),
            ),
            (
                r"C:\Users\a\AppData\Local\Roblox\Versions\version-1\R.exe",
                Some(r"C:\Users\a\AppData\Local\Roblox"),
            ),
            (
                r"D:\Downloads\F\Factorio\bin\x64\factorio.exe",
                Some(r"D:\Downloads\F\Factorio"),
            ),
            (r"D:\Jogo.exe", None),
            (r"D:\Games\jogo.exe", None),
            (r"C:\Program Files\bin\x.exe", None),
            (r"C:\Lib\common\x.exe", None),
        ];
        for (exe, want) in cases {
            assert_eq!(root(&m, exe).as_deref(), want, "{exe}");
        }
    }

    #[test]
    fn only_existing_executables_count() {
        let k = |id: &str| format!(r"{STORE}\{id}");
        let m = Memory::new()
            .file(r"D:\Jogos\Exemplo\game\exemplo.exe", "x")
            .key(
                Hive::CurrentUser,
                View::Native,
                &k("a"),
                &[(
                    "MatchedExeFullPath",
                    Value::Text(r"D:\Jogos\Exemplo\game\exemplo.exe".into()),
                )],
            )
            .key(
                Hive::CurrentUser,
                View::Native,
                &k("b"),
                &[(
                    "MatchedExeFullPath",
                    Value::Text(r"D:\Velho\Binaries\Win64\x.exe".into()),
                )],
            )
            .key(
                Hive::CurrentUser,
                View::Native,
                &k("c"),
                &[("TitleId", Value::Number(1))],
            );
        let r = recognized(&m);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].root, PathBuf::from(r"D:\Jogos\Exemplo"));
        assert!(r[0].source.contains("MatchedExeFullPath"));
    }
}
