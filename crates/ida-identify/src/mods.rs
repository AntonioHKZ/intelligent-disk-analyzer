//! Mods dos jogos: dentro da pasta do jogo, em AppData e em gerenciadores de
//! mods (que podem ficar em outra unidade). Catálogo provisório: vai para o
//! pacote de regras na etapa 6.
//!
//! Gerenciadores reconhecidos pela estrutura, sem depender do nome do app:
//! - pasta com o identificador do jogo na Nexus (`skyrimse`, `baldursgate3`...)
//!   contendo o banco de mesmo nome (`skyrimse.db`);
//! - pasta de preparo do Vortex (arquivo `__vortex_staging_folder`);
//! - Mod Organizer 2: `ModOrganizer.ini` com `gameName=` e a pasta `mods`.

use std::path::{Path, PathBuf};

use ida_index::{Index, NodeId};

use crate::{key_of, local_dir, Sources};

/// Identificadores de jogo usados pela Nexus Mods e pelos gerenciadores.
pub const GAME_IDS: &[(&str, &str)] = &[
    ("skyrimse", "The Elder Scrolls V: Skyrim Special Edition"),
    (
        "skyrimspecialedition",
        "The Elder Scrolls V: Skyrim Special Edition",
    ),
    ("skyrim", "The Elder Scrolls V: Skyrim"),
    ("baldursgate3", "Baldur's Gate 3"),
    ("cyberpunk2077", "Cyberpunk 2077"),
    ("fallout4", "Fallout 4"),
    ("falloutnv", "Fallout: New Vegas"),
    ("starfield", "Starfield"),
    ("witcher3", "The Witcher 3"),
    ("stardewvalley", "Stardew Valley"),
    ("eldenring", "Elden Ring"),
    ("oblivion", "The Elder Scrolls IV: Oblivion"),
    (
        "oblivionremastered",
        "The Elder Scrolls IV: Oblivion Remastered",
    ),
    ("morrowind", "The Elder Scrolls III: Morrowind"),
];

/// (caminho relativo, o que é).
type Places = &'static [(&'static str, &'static str)];

/// Pastas de mods conhecidas, por jogo: (chave do nome, dentro da pasta do
/// jogo, em AppData\Local).
const KNOWN: &[(&str, Places, Places)] = &[
    (
        "baldursgate3",
        &[("bin\\NativeMods", "Mods nativos (Native Mod Loader)")],
        &[("Larian Studios\\Baldur's Gate 3\\Mods", "Mods")],
    ),
    (
        "cyberpunk2077",
        &[
            ("archive\\pc\\mod", "Mods (archive\\pc\\mod)"),
            ("mods", "Mods (REDmod)"),
            ("r6\\scripts", "Scripts de mods (r6\\scripts)"),
            ("r6\\tweaks", "Ajustes de mods (r6\\tweaks)"),
            ("red4ext", "RED4ext e plugins"),
            ("bin\\x64\\plugins", "Plugins (Cyber Engine Tweaks)"),
        ],
        &[],
    ),
    (
        "theelderscrollsvskyrimspecialedition",
        &[("Data\\SKSE", "Script Extender (SKSE)")],
        &[],
    ),
    (
        "skyrimspecialedition",
        &[("Data\\SKSE", "Script Extender (SKSE)")],
        &[],
    ),
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ModFolder {
    pub game: String,
    pub location: PathBuf,
    /// O que é ("Mods", "Script Extender (SKSE)"...).
    pub what: String,
    /// Como foi achada ("pasta do jogo", "AppData", "gerenciador de mods"...).
    pub how: &'static str,
}

/// Nome do jogo para um identificador da Nexus.
pub fn game_for_id(id: &str) -> Option<&'static str> {
    GAME_IDS
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(id))
        .map(|(_, n)| *n)
}

fn join(base: &Path, rel: &str) -> PathBuf {
    PathBuf::from(format!(
        "{}\\{}",
        base.to_string_lossy().trim_end_matches('\\'),
        rel
    ))
}

/// A pasta existe e não está vazia?
fn has_content(src: &dyn Sources, p: &Path) -> bool {
    !src.list_dir(p).unwrap_or_default().is_empty()
}

/// Pastas de mods conhecidas dos jogos instalados `games` (nome, pasta).
pub fn known(src: &dyn Sources, games: &[(String, PathBuf)]) -> Vec<ModFolder> {
    let local = src.env("LOCALAPPDATA").and_then(|p| local_dir(&p));
    let mut out = Vec::new();
    for (name, location) in games {
        let k = key_of(name);
        let Some((_, inside, appdata)) = KNOWN.iter().find(|(key, _, _)| *key == k) else {
            continue;
        };
        for (rel, what) in *inside {
            let p = join(location, rel);
            if has_content(src, &p) {
                out.push(ModFolder {
                    game: name.clone(),
                    location: p,
                    what: (*what).to_owned(),
                    how: "pasta do jogo",
                });
            }
        }
        if let Some(local) = &local {
            for (rel, what) in *appdata {
                let p = join(local, rel);
                if has_content(src, &p) {
                    out.push(ModFolder {
                        game: name.clone(),
                        location: p,
                        what: (*what).to_owned(),
                        how: "AppData",
                    });
                }
            }
        }
    }
    out
}

/// `gameName=` do `ModOrganizer.ini` (seção `[General]`).
pub fn mo2_game(ini: &str) -> Option<String> {
    let mut general = false;
    for line in ini.lines().take(10_000) {
        let l = line.trim();
        if l.starts_with('[') {
            general = l.eq_ignore_ascii_case("[General]");
            continue;
        }
        if general {
            if let Some((k, v)) = l.split_once('=') {
                if k.trim().eq_ignore_ascii_case("gameName") {
                    let v = v.trim().trim_matches('"');
                    return (!v.is_empty()).then(|| v.to_owned());
                }
            }
        }
    }
    None
}

/// Pastas de gerenciadores de mods no índice: (item, jogo, como).
/// `src` lê o `ModOrganizer.ini` quando há um; o caminho absoluto vem do
/// índice (raiz `X:`).
/// Dentro de uma pasta temporária ou da Lixeira: cópias de passagem, não um
/// gerenciador de mods em uso (achado na medição: uma pasta de teste em
/// `AppData\Local\Temp` com a estrutura de um gerenciador travava a pasta Temp
/// inteira como "mods").
fn passageiro(idx: &Index, d: NodeId) -> bool {
    let mut cur = idx.parent(d);
    let mut steps = 0;
    while let Some(p) = cur {
        let n = idx.name(p);
        if n.eq_ignore_ascii_case("Temp") || n.eq_ignore_ascii_case("$Recycle.Bin") {
            return true;
        }
        cur = idx.parent(p);
        steps += 1;
        if steps > idx.len() {
            break;
        }
    }
    false
}

pub fn managers_in_index(
    idx: &Index,
    src: Option<&dyn Sources>,
) -> Vec<(NodeId, String, &'static str)> {
    let mut out = Vec::new();
    for d in (0..idx.len() as NodeId).filter(|&n| idx.is_dir(n)) {
        let name = idx.name(d);
        if game_for_id(name).is_none()
            && !name.eq_ignore_ascii_case("mods")
            && !idx
                .children(d)
                .any(|c| idx.name(c).eq_ignore_ascii_case("ModOrganizer.ini"))
        {
            continue;
        }
        if passageiro(idx, d) {
            continue;
        }
        let file = |f: &str| {
            idx.children(d)
                .any(|c| !idx.is_dir(c) && idx.name(c).eq_ignore_ascii_case(f))
        };
        let dir = |f: &str| {
            idx.children(d)
                .find(|&c| idx.is_dir(c) && idx.name(c).eq_ignore_ascii_case(f))
        };
        if let Some(game) = game_for_id(name) {
            if file(&format!("{name}.db")) && (dir("depot").is_some() || dir("downloads").is_some())
            {
                out.push((d, game.to_owned(), "gerenciador de mods"));
                continue;
            }
            if file("__vortex_staging_folder") {
                out.push((d, game.to_owned(), "Vortex"));
                continue;
            }
        }
        if file("ModOrganizer.ini") {
            if let (Some(mods), Some(src)) = (dir("mods"), src) {
                let ini = PathBuf::from(format!("{}\\ModOrganizer.ini", idx.path(d, '\\')));
                if let Some(game) = src
                    .read_file(&ini, 1024 * 1024)
                    .ok()
                    .and_then(|b| mo2_game(&String::from_utf8_lossy(&b)))
                {
                    out.push((mods, game, "Mod Organizer 2"));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Memory;
    use ida_index::{flags, EntryMeta, IndexBuilder};

    #[test]
    fn known_folders_with_content_only() {
        let m = Memory::new()
            .var("LOCALAPPDATA", r"C:\Users\Ana\AppData\Local")
            .file(
                r"C:\Users\Ana\AppData\Local\Larian Studios\Baldur's Gate 3\Mods\a.pak",
                "x",
            )
            .file(
                r"D:\Steam\common\Cyberpunk 2077\archive\pc\mod\x.archive",
                "x",
            )
            .file(r"D:\Steam\common\Cyberpunk 2077\red4ext\plugins\p.dll", "x")
            .file(
                r"D:\Steam\common\Cyberpunk 2077\archive\pc\content\base.archive",
                "x",
            );
        let games = [
            (
                "Baldurs Gate 3".to_owned(),
                PathBuf::from(r"C:\Lib\Baldurs Gate 3"),
            ),
            (
                "Cyberpunk 2077".to_owned(),
                PathBuf::from(r"D:\Steam\common\Cyberpunk 2077"),
            ),
            ("Outro".to_owned(), PathBuf::from(r"D:\Outro")),
        ];
        let got: Vec<(String, &str)> = known(&m, &games)
            .into_iter()
            .map(|f| (f.location.to_string_lossy().into_owned(), f.how))
            .collect();
        assert_eq!(
            got,
            [
                (
                    r"C:\Users\Ana\AppData\Local\Larian Studios\Baldur's Gate 3\Mods".to_owned(),
                    "AppData"
                ),
                (
                    r"D:\Steam\common\Cyberpunk 2077\archive\pc\mod".to_owned(),
                    "pasta do jogo"
                ),
                (
                    r"D:\Steam\common\Cyberpunk 2077\red4ext".to_owned(),
                    "pasta do jogo"
                ),
            ]
        );
    }

    #[test]
    fn mod_managers_by_structure() {
        let mut b = IndexBuilder::new(0, "D:");
        for (key, parent, name, dir) in [
            (1, 0, "Mods", true),
            (2, 1, "dados", true),
            (3, 2, "games", true),
            (4, 3, "skyrimse", true),
            (5, 4, "skyrimse.db", false),
            (6, 4, "depot", true),
            (7, 3, "cyberpunk2077", true),
            (8, 7, "cyberpunk2077.db", false),
            (9, 7, "downloads", true),
            (10, 0, "Vortex Mods", true),
            (11, 10, "baldursgate3", true),
            (12, 11, "__vortex_staging_folder", false),
            (20, 0, "MO2", true),
            (21, 20, "ModOrganizer.ini", false),
            (22, 20, "mods", true),
            // Pasta com nome de jogo mas sem a estrutura: não é gerenciador.
            (30, 0, "skyrimse", true),
            (31, 30, "nota.txt", false),
            // A mesma estrutura numa pasta temporária: cópia de passagem.
            (40, 0, "Temp", true),
            (41, 40, "teste", true),
            (42, 41, "cyberpunk2077", true),
            (43, 42, "cyberpunk2077.db", false),
            (44, 42, "downloads", true),
        ] {
            b.push(
                name,
                EntryMeta {
                    key,
                    parent_key: parent,
                    flags: if dir { flags::DIR } else { 0 },
                    ..Default::default()
                },
            );
        }
        let idx = b.finish();
        let m = Memory::new().file(
            r"D:\MO2\ModOrganizer.ini",
            "[General]\ngameName=Fallout 4\n[Settings]\nx=1\n",
        );
        let got: Vec<(String, String, &str)> = managers_in_index(&idx, Some(&m))
            .into_iter()
            .map(|(n, g, h)| (idx.path(n, '\\'), g, h))
            .collect();
        assert_eq!(
            got,
            [
                (
                    r"D:\Mods\dados\games\skyrimse".into(),
                    "The Elder Scrolls V: Skyrim Special Edition".into(),
                    "gerenciador de mods"
                ),
                (
                    r"D:\Mods\dados\games\cyberpunk2077".into(),
                    "Cyberpunk 2077".into(),
                    "gerenciador de mods"
                ),
                (
                    r"D:\Vortex Mods\baldursgate3".into(),
                    "Baldur's Gate 3".into(),
                    "Vortex"
                ),
                (r"D:\MO2\mods".into(), "Fallout 4".into(), "Mod Organizer 2"),
            ]
        );
        assert_eq!(
            mo2_game("[Settings]\ngameName=Errado\n[General]\n gameName = \"Skyrim\"\n"),
            Some("Skyrim".into())
        );
    }
}
