//! Assinaturas de motor de jogo (ADR 0006): a estrutura de pastas e arquivos
//! que cada motor deixa num jogo pronto. Calculado só sobre o índice (nada é
//! lido do disco além da análise), com confiança média.
//!
//! Cada assinatura exige mais de um sinal, para não confundir um jogo com o
//! editor do motor, um projeto em desenvolvimento ou um instalador:
//! - Unity: `X.exe`, `X_Data` e `UnityPlayer.dll` na mesma pasta;
//! - Unreal: `Engine\Binaries` e uma pasta de projeto com `Content\Paks`;
//! - Godot: `X.exe` com `X.pck` (ou `data.pck`);
//! - GameMaker: um `.exe` com `data.win`;
//! - Source: `bin\engine.dll` e uma pasta com `*_dir.vpk`;
//! - RPG Maker: `Game.exe` com arquivo `.rgss*` ou `js\rpg_core.js` / `js\rmmz_core.js`;
//! - Ren'Py: um `.exe` com as pastas `renpy` e `game`.

use std::collections::HashSet;

use ida_index::{Index, NodeId};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Engine {
    Unity,
    Unreal,
    Godot,
    GameMaker,
    Source,
    RpgMaker,
    RenPy,
}

impl Engine {
    pub fn name(self) -> &'static str {
        match self {
            Engine::Unity => "Unity",
            Engine::Unreal => "Unreal Engine",
            Engine::Godot => "Godot",
            Engine::GameMaker => "GameMaker",
            Engine::Source => "Source",
            Engine::RpgMaker => "RPG Maker",
            Engine::RenPy => "Ren'Py",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Detected {
    /// Pasta do jogo (onde a assinatura está).
    pub node: NodeId,
    pub engine: Engine,
    /// Os arquivos e pastas que formam a assinatura.
    pub evidence: String,
    /// Unreal: nome da pasta do projeto (usado nos saves em AppData).
    pub project: Option<String>,
}

struct Kid<'a> {
    id: NodeId,
    name: &'a str,
    dir: bool,
}

fn eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

fn child_dir(idx: &Index, n: NodeId, name: &str) -> Option<NodeId> {
    idx.children(n)
        .find(|&c| idx.is_dir(c) && eq(idx.name(c), name))
}

fn child_file(idx: &Index, n: NodeId, name: &str) -> bool {
    idx.children(n)
        .any(|c| !idx.is_dir(c) && eq(idx.name(c), name))
}

fn ends_with_ci(s: &str, suffix: &str) -> bool {
    s.len() >= suffix.len()
        && s.is_char_boundary(s.len() - suffix.len())
        && eq(&s[s.len() - suffix.len()..], suffix)
}

/// Assinatura na própria pasta `d`, se houver.
pub fn detect_at(idx: &Index, d: NodeId) -> Option<Detected> {
    if (d as usize) >= idx.len() || !idx.is_dir(d) {
        return None;
    }
    let kids: Vec<Kid> = idx
        .children(d)
        .map(|id| Kid {
            id,
            name: idx.name(id),
            dir: idx.is_dir(id),
        })
        .collect();
    let file = |n: &str| kids.iter().any(|k| !k.dir && eq(k.name, n));
    let dir = |n: &str| kids.iter().find(|k| k.dir && eq(k.name, n)).map(|k| k.id);
    let exes: Vec<&str> = kids
        .iter()
        .filter(|k| !k.dir && ends_with_ci(k.name, ".exe"))
        .map(|k| &k.name[..k.name.len() - 4])
        .collect();
    let found = |engine, evidence: String| {
        Some(Detected {
            node: d,
            engine,
            evidence,
            project: None,
        })
    };

    if file("UnityPlayer.dll") {
        if let Some(s) = exes.iter().find(|s| dir(&format!("{s}_Data")).is_some()) {
            return found(
                Engine::Unity,
                format!("{s}.exe, {s}_Data e UnityPlayer.dll"),
            );
        }
    }
    if let Some(engine) = dir("Engine") {
        if child_dir(idx, engine, "Binaries").is_some() {
            let project = kids
                .iter()
                .filter(|k| k.dir && !eq(k.name, "Engine"))
                .find(|k| {
                    child_dir(idx, k.id, "Content")
                        .and_then(|c| child_dir(idx, c, "Paks"))
                        .is_some()
                });
            if let Some(p) = project {
                return Some(Detected {
                    node: d,
                    engine: Engine::Unreal,
                    evidence: format!("Engine\\Binaries e {}\\Content\\Paks", p.name),
                    project: Some(p.name.to_owned()),
                });
            }
        }
    }
    if !exes.is_empty() {
        if let Some(s) = exes.iter().find(|s| file(&format!("{s}.pck"))) {
            return found(Engine::Godot, format!("{s}.exe e {s}.pck"));
        }
        if file("data.pck") {
            return found(Engine::Godot, format!("{}.exe e data.pck", exes[0]));
        }
        if file("data.win") {
            return found(Engine::GameMaker, format!("{}.exe e data.win", exes[0]));
        }
        if dir("renpy").is_some() && dir("game").is_some() {
            return found(
                Engine::RenPy,
                format!("{}.exe e as pastas renpy e game", exes[0]),
            );
        }
    }
    if file("Game.exe") {
        if let Some(r) = kids.iter().find(|k| {
            !k.dir
                && (ends_with_ci(k.name, ".rgss3a")
                    || ends_with_ci(k.name, ".rgss2a")
                    || ends_with_ci(k.name, ".rgssad"))
        }) {
            return found(Engine::RpgMaker, format!("Game.exe e {}", r.name));
        }
        let js = dir("www")
            .and_then(|w| child_dir(idx, w, "js"))
            .or_else(|| dir("js"));
        if let Some(js) = js {
            if child_file(idx, js, "rpg_core.js") || child_file(idx, js, "rmmz_core.js") {
                return found(Engine::RpgMaker, "Game.exe e js\\rpg_core.js".into());
            }
        }
    }
    if let Some(bin) = dir("bin") {
        if child_file(idx, bin, "engine.dll") {
            let vpk = kids.iter().filter(|k| k.dir).find(|k| {
                idx.children(k.id)
                    .any(|c| !idx.is_dir(c) && ends_with_ci(idx.name(c), "_dir.vpk"))
            });
            if let Some(v) = vpk {
                return found(
                    Engine::Source,
                    format!("bin\\engine.dll e {}\\*_dir.vpk", v.name),
                );
            }
        }
    }
    None
}

/// Jogos por assinatura de motor em todo o índice. Uma assinatura dentro de
/// outra (ex.: ferramentas dentro de um jogo) fica de fora: vale a de cima.
pub fn detect(idx: &Index) -> Vec<Detected> {
    let mut found: Vec<Detected> = (0..idx.len() as NodeId)
        .filter(|&n| idx.is_dir(n))
        .filter_map(|n| detect_at(idx, n))
        .collect();
    let roots: HashSet<NodeId> = found.iter().map(|d| d.node).collect();
    found.retain(|d| {
        let mut cur = idx.parent(d.node);
        while let Some(p) = cur {
            if roots.contains(&p) {
                return false;
            }
            cur = idx.parent(p);
        }
        true
    });
    found
}

#[cfg(test)]
mod tests {
    use super::*;
    use ida_index::{flags, EntryMeta, IndexBuilder};

    /// (chave, pai, nome, pasta)
    fn index(entries: &[(u64, u64, &str, bool)]) -> Index {
        let mut b = IndexBuilder::new(0, "D:");
        for &(key, parent, name, dir) in entries {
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
        b.finish()
    }

    fn engines(idx: &Index) -> Vec<(String, Engine)> {
        detect(idx)
            .into_iter()
            .map(|d| (idx.name(d.node).to_owned(), d.engine))
            .collect()
    }

    #[test]
    fn each_engine_signature() {
        let idx = index(&[
            (1, 0, "Jogo Unity", true),
            (2, 1, "Jogo.exe", false),
            (3, 1, "Jogo_Data", true),
            (4, 1, "UnityPlayer.dll", false),
            (10, 0, "Jogo Unreal", true),
            (11, 10, "Engine", true),
            (12, 11, "Binaries", true),
            (13, 10, "Projeto", true),
            (14, 13, "Content", true),
            (15, 14, "Paks", true),
            (16, 10, "Jogo.exe", false),
            (20, 0, "Jogo Godot", true),
            (21, 20, "J.exe", false),
            (22, 20, "J.pck", false),
            (30, 0, "Jogo GM", true),
            (31, 30, "x.exe", false),
            (32, 30, "data.win", false),
            (40, 0, "Jogo RM", true),
            (41, 40, "Game.exe", false),
            (42, 40, "Game.rgss3a", false),
            (50, 0, "Jogo MV", true),
            (51, 50, "Game.exe", false),
            (52, 50, "www", true),
            (53, 52, "js", true),
            (54, 53, "rpg_core.js", false),
            (60, 0, "Novel", true),
            (61, 60, "Novel.exe", false),
            (62, 60, "renpy", true),
            (63, 60, "game", true),
            (70, 0, "Jogo Source", true),
            (71, 70, "bin", true),
            (72, 71, "engine.dll", false),
            (73, 70, "jogo", true),
            (74, 73, "pak01_dir.vpk", false),
        ]);
        let mut got = engines(&idx);
        got.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            got,
            [
                ("Jogo GM".into(), Engine::GameMaker),
                ("Jogo Godot".into(), Engine::Godot),
                ("Jogo MV".into(), Engine::RpgMaker),
                ("Jogo RM".into(), Engine::RpgMaker),
                ("Jogo Source".into(), Engine::Source),
                ("Jogo Unity".into(), Engine::Unity),
                ("Jogo Unreal".into(), Engine::Unreal),
                ("Novel".into(), Engine::RenPy),
            ]
        );
        let u = detect(&idx)
            .into_iter()
            .find(|d| d.engine == Engine::Unreal)
            .unwrap();
        assert_eq!(u.project.as_deref(), Some("Projeto"));
    }

    #[test]
    fn partial_signatures_are_not_games() {
        let idx = index(&[
            // Editor/biblioteca: UnityPlayer.dll sem X.exe + X_Data.
            (1, 0, "Unity Editor", true),
            (2, 1, "UnityPlayer.dll", false),
            (3, 1, "Unity.exe", false),
            (4, 1, "Data", true),
            // Código-fonte do Unreal: Engine\Binaries sem Content\Paks.
            (10, 0, "UnrealEngine", true),
            (11, 10, "Engine", true),
            (12, 11, "Binaries", true),
            (13, 10, "Templates", true),
            // Projeto Godot: .pck sem executável.
            (20, 0, "projeto", true),
            (21, 20, "data.pck", false),
            // Instalador (repack).
            (30, 0, "Repack", true),
            (31, 30, "setup.exe", false),
            (32, 30, "fg-01.bin", false),
            // Game.exe sozinho.
            (40, 0, "Algo", true),
            (41, 40, "Game.exe", false),
        ]);
        assert!(engines(&idx).is_empty(), "{:?}", engines(&idx));
    }

    #[test]
    fn nested_signature_counts_once() {
        let idx = index(&[
            (1, 0, "Jogo", true),
            (2, 1, "Jogo.exe", false),
            (3, 1, "Jogo_Data", true),
            (4, 1, "UnityPlayer.dll", false),
            (5, 1, "Ferramenta", true),
            (6, 5, "F.exe", false),
            (7, 5, "data.win", false),
        ]);
        assert_eq!(engines(&idx), [("Jogo".into(), Engine::Unity)]);
    }
}
