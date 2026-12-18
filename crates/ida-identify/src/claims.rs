//! Das descobertas dos provedores às alegações sobre itens do índice.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use ida_classify::builtin::{self, Context};
use ida_classify::{Category, Claim, Confidence, Evidence, Layer, Safety, Scope};
use ida_index::{Index, NodeId};

use crate::games::{self, Found, Kind};
use crate::programs::{self, broad, shared_component, Package, Program, Stats};
use crate::{key_of, Sources};

fn norm(s: &str) -> String {
    s.replace('/', "\\").trim_end_matches('\\').to_lowercase()
}

/// Item do índice no caminho absoluto `path`, sendo `root` o caminho da raiz
/// analisada (`C:\` ou uma pasta). `None` se estiver fora dela ou não existir.
pub fn locate(idx: &Index, root: &str, path: &Path) -> Option<NodeId> {
    let r = norm(root);
    let p = norm(&path.to_string_lossy());
    if p == r {
        return Some(Index::ROOT);
    }
    let rest = p.strip_prefix(&r)?.strip_prefix('\\')?;
    // Os nomes do índice têm a grafia original; a busca não diferencia maiúsculas.
    idx.lookup(rest.split('\\').filter(|s| !s.is_empty()))
}

/// Pasta de pacote dentro de `WindowsApps` (a pasta em si é ampla; a de um
/// pacote, não).
fn package_dir_ok(root: &Path) -> bool {
    let s = root.to_string_lossy().replace('/', "\\");
    let parts: Vec<&str> = s.split('\\').filter(|p| !p.is_empty()).collect();
    let in_windowsapps = parts.len() >= 3 && parts[2].eq_ignore_ascii_case("WindowsApps");
    in_windowsapps || !broad(root)
}

/// Unidade da raiz (`C:`), se a raiz tiver uma.
fn drive_of(root: &str) -> Option<String> {
    let b = root.as_bytes();
    (b.len() >= 2 && b[0].is_ascii_alphabetic() && b[1] == b':').then(|| root[..2].to_owned())
}

fn program_files(root: &str) -> Vec<String> {
    drive_of(root)
        .map(|d| {
            ["Program Files", "Program Files (x86)"]
                .iter()
                .map(|p| format!("{d}\\{p}"))
                .collect()
        })
        .unwrap_or_default()
}

/// Nome do programa sem versão nem arquitetura ("Node.js 20.11.0 (x64)" → "nodejs").
fn name_key(name: &str) -> String {
    let kept: Vec<&str> = name
        .split_whitespace()
        .filter(|t| !t.chars().any(|c| c.is_ascii_digit()))
        .filter(|t| {
            !["x64", "x86", "(x64)", "(x86)", "-"].contains(&t.to_ascii_lowercase().as_str())
        })
        .collect();
    key_of(&kept.join(" "))
}

/// Editora sem o tipo de empresa ("NVIDIA Corporation" → "nvidia").
fn publisher_key(p: &str) -> String {
    let mut s = p.trim().trim_end_matches('.').to_owned();
    for suffix in [
        ", Inc",
        " Inc",
        " Corporation",
        " Corp",
        " LLC",
        " Ltd",
        " GmbH",
        " S.A",
        " Co., Ltd",
        " Limited",
    ] {
        if s.to_ascii_lowercase()
            .ends_with(&suffix.to_ascii_lowercase())
        {
            s.truncate(s.len() - suffix.len());
            break;
        }
    }
    key_of(&s)
}

/// Pastas de primeiro nível de Arquivos de Programas que não têm alegação
/// própria mas contêm programas reconhecidos (ex.: `NVIDIA Corporation`, com
/// o instalador declarado numa subpasta): viram pasta do fabricante.
fn vendor_folders(idx: &Index, root: &str, found: &[Claim]) -> Vec<Claim> {
    let tops: HashSet<NodeId> = program_files(root)
        .iter()
        .filter_map(|pf| locate(idx, root, Path::new(pf)))
        .flat_map(|n| {
            idx.children(n)
                .filter(|&c| idx.is_dir(c))
                .collect::<Vec<_>>()
        })
        .collect();
    let claimed: HashSet<NodeId> = found.iter().map(|c| c.node).collect();
    let mut inside: HashMap<NodeId, Vec<&Claim>> = HashMap::new();
    for c in found {
        let mut cur = idx.parent(c.node);
        while let Some(p) = cur {
            if tops.contains(&p) {
                if !claimed.contains(&p) {
                    inside.entry(p).or_default().push(c);
                }
                break;
            }
            cur = idx.parent(p);
        }
    }
    let mut out = Vec::new();
    for (node, cs) in inside {
        let mut owners: Vec<&str> = cs.iter().filter_map(|c| c.owner.as_deref()).collect();
        owners.sort_unstable();
        owners.dedup();
        let extra = owners.len().saturating_sub(3);
        let mut names = owners
            .iter()
            .take(3)
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        if extra > 0 {
            names.push_str(&format!(" e mais {extra}"));
        }
        out.push(Claim {
            node,
            scope: Scope::Subtree,
            category: cs[0].category,
            safety: Safety::DoNotModify,
            owner: Some(idx.name(node).to_owned()),
            evidence: Evidence {
                layer: Layer::Provider,
                confidence: Confidence::Medium,
                what: format!("Pasta que contém programas instalados: {names}"),
                source: cs[0].evidence.source.clone(),
            },
        });
    }
    out
}

/// Programas sem pasta conhecida, ligados por nome a uma pasta de primeiro
/// nível de Arquivos de Programas (do programa ou do fabricante).
fn by_folder_name(
    idx: &Index,
    root: &str,
    progs: &[Program],
    taken: &HashSet<NodeId>,
) -> Vec<Claim> {
    let mut folders: HashMap<String, NodeId> = HashMap::new();
    for pf in program_files(root) {
        let Some(n) = locate(idx, root, Path::new(&pf)) else {
            continue;
        };
        for c in idx.children(n).filter(|&c| idx.is_dir(c)) {
            let path = format!("{pf}\\{}", idx.name(c));
            if !broad(Path::new(&path)) && !taken.contains(&c) {
                folders.entry(key_of(idx.name(c))).or_insert(c);
            }
        }
    }
    // Pasta → (programas pelo nome, programas pela editora, editora).
    type Hit<'a> = (Vec<&'a Program>, Vec<&'a Program>, String);
    let mut hits: HashMap<NodeId, Hit<'_>> = HashMap::new();
    for p in progs.iter().filter(|p| p.location.is_none()) {
        let nk = name_key(&p.name);
        if nk.len() >= 3 {
            if let Some(n) = folders.get(&nk) {
                hits.entry(*n).or_default().0.push(p);
                continue;
            }
        }
        if let Some(pb) = &p.publisher {
            let short = publisher_key(pb);
            let found = folders
                .get(&key_of(pb))
                .or_else(|| folders.get(&short).filter(|_| short.len() >= 3));
            if let Some(n) = found {
                let e = hits.entry(*n).or_default();
                e.1.push(p);
                e.2 = pb.clone();
            }
        }
    }
    let list = |v: &[&Program]| {
        let mut names: Vec<&str> = v.iter().map(|p| p.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        let extra = names.len().saturating_sub(3);
        let mut s = names.into_iter().take(3).collect::<Vec<_>>().join(", ");
        if extra > 0 {
            s.push_str(&format!(" e mais {extra}"));
        }
        s
    };
    let mut out = Vec::new();
    for (node, (named, published, publisher)) in hits {
        let (what, owner, key) = match named.first() {
            Some(first) => (
                format!(
                    "Pasta com o nome de um programa instalado: {}",
                    list(&named)
                ),
                first.name.clone(),
                first.key.clone(),
            ),
            None => (
                format!(
                    "Pasta do fabricante {publisher}, que tem programas instalados: {}",
                    list(&published)
                ),
                publisher.clone(),
                published[0].key.clone(),
            ),
        };
        out.push(Claim {
            node,
            scope: Scope::Subtree,
            category: Category::Program,
            safety: Safety::DoNotModify,
            owner: Some(owner),
            evidence: Evidence {
                layer: Layer::Provider,
                confidence: Confidence::Medium,
                what,
                source: format!("Registro: {key} (pasta ligada pelo nome)"),
            },
        });
    }
    out
}

/// Alegações dos programas e pacotes que ficam dentro da raiz analisada.
pub fn program_claims(idx: &Index, root: &str, progs: &[Program], pkgs: &[Package]) -> Vec<Claim> {
    let mut out = Vec::new();
    for p in progs {
        let Some(node) = p.location.as_deref().and_then(|l| locate(idx, root, l)) else {
            continue;
        };
        let shared = shared_component(&p.name);
        let mut what = if shared {
            format!("Componente compartilhado: {}", p.name)
        } else {
            format!("Programa instalado: {}", p.name)
        };
        if let Some(pb) = &p.publisher {
            what.push_str(&format!(" ({pb})"));
        }
        if !shared {
            what.push_str(". Remova pelo desinstalador dele, não apagando a pasta");
        }
        out.push(Claim {
            node,
            scope: Scope::Subtree,
            category: if shared {
                Category::SharedComponent
            } else {
                Category::Program
            },
            safety: Safety::DoNotModify,
            owner: Some(p.name.clone()),
            evidence: Evidence {
                layer: Layer::Provider,
                confidence: if p.inferred {
                    Confidence::Medium
                } else {
                    Confidence::High
                },
                what,
                source: format!(
                    "Registro: {} → {}{}",
                    p.key,
                    p.location_from,
                    if p.inferred { " (pasta deduzida)" } else { "" }
                ),
            },
        });
    }
    for k in pkgs {
        if !package_dir_ok(&k.root) {
            continue;
        }
        let Some(node) = locate(idx, root, &k.root) else {
            continue;
        };
        out.push(Claim {
            node,
            scope: Scope::Subtree,
            category: Category::Program,
            safety: Safety::DoNotModify,
            owner: Some(k.name.clone()),
            evidence: Evidence {
                layer: Layer::Provider,
                confidence: Confidence::High,
                what: format!("Aplicativo da Microsoft Store: {}", k.name),
                source: format!("Registro: {} → PackageRootFolder", k.key),
            },
        });
    }
    out.extend(vendor_folders(idx, root, &out));
    let taken: HashSet<NodeId> = out.iter().map(|c| c.node).collect();
    out.extend(by_folder_name(idx, root, progs, &taken));
    out
}

/// Alegações dos jogos, das pastas que pertencem a eles (mods, caches) e
/// das bibliotecas dos launchers.
pub fn game_claims(idx: &Index, root: &str, found: &Found) -> Vec<Claim> {
    let mut out = Vec::new();
    let mut push = |path: &Path,
                    category,
                    safety,
                    owner: &str,
                    what: String,
                    source: &str,
                    confidence: Confidence| {
        if let Some(node) = locate(idx, root, path) {
            out.push(Claim {
                node,
                scope: Scope::Subtree,
                category,
                safety,
                owner: Some(owner.to_owned()),
                evidence: Evidence {
                    layer: Layer::Provider,
                    confidence,
                    what,
                    source: source.to_owned(),
                },
            });
        }
    };
    for l in &found.libraries {
        let n = l.launcher.name();
        push(
            &l.location,
            Category::Game,
            Safety::DoNotModify,
            n,
            format!("Biblioteca de jogos do {n}"),
            &l.source,
            Confidence::High,
        );
    }
    for g in &found.games {
        let n = g.launcher.name();
        let (category, what) = match g.kind {
            Kind::Game => (
                Category::Game,
                format!(
                    "Jogo do {n}: {}. Para mover ou desinstalar, use o próprio {n}",
                    g.name
                ),
            ),
            Kind::App => (
                Category::Program,
                format!(
                    "Aplicativo instalado pelo {n}: {}. Desinstale pelo {n}",
                    g.name
                ),
            ),
            Kind::Shared => (
                Category::SharedComponent,
                format!("{}: componentes usados por vários jogos do {n}", g.name),
            ),
        };
        push(
            &g.location,
            category,
            Safety::DoNotModify,
            &g.name,
            what,
            &g.source,
            g.confidence,
        );
    }
    for p in &found.parts {
        let (category, safety) = if p.cache {
            (Category::Cache, Safety::Review)
        } else {
            (Category::Game, Safety::DoNotModify)
        };
        push(
            &p.location,
            category,
            safety,
            &p.game,
            format!("{} de {}", p.what, p.game),
            &p.source,
            Confidence::High,
        );
    }
    out
}

/// Jogo sem launcher achado por heurística (motor ou Game Bar).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LooseGame {
    pub node: NodeId,
    pub name: String,
    /// "motor Unity", "reconhecido pelo Windows (Game Bar)"...
    pub via: String,
    /// Tem entrada de desinstalação própria na mesma pasta.
    pub uninstaller: bool,
    /// Unreal: nome da pasta do projeto (saves em AppData).
    pub project: Option<String>,
}

/// Resultado da identificação de uma raiz analisada.
#[derive(Clone, Debug, Default)]
pub struct Outcome {
    /// Alegações dos provedores e heurísticas (sem as confirmações do usuário).
    pub claims: Vec<Claim>,
    pub ctx: Context,
    pub stats: Stats,
    /// Jogos dos launchers.
    pub found: Found,
    /// Jogos sem launcher dentro da raiz analisada.
    pub loose: Vec<LooseGame>,
    /// Saves fora da pasta dos jogos.
    pub saves: Vec<crate::saves::Save>,
    /// Pastas de mods (na pasta do jogo, em AppData e em gerenciadores).
    pub mods: Vec<crate::mods::ModFolder>,
}

/// Pastas de mods: conhecidas dos jogos instalados e de gerenciadores de
/// mods dentro da raiz analisada (que pode ser outra unidade). O nome do jogo
/// do gerenciador vira o do jogo instalado quando os dois batem.
pub fn find_mods(
    src: &dyn Sources,
    idx: &Index,
    games: &[(String, std::path::PathBuf)],
) -> Vec<crate::mods::ModFolder> {
    let mut out = crate::mods::known(src, games);
    for (node, game, how) in crate::mods::managers_in_index(idx, Some(src)) {
        let k = key_of(&game);
        let game = games
            .iter()
            .find(|(n, _)| key_of(n) == k)
            .map(|(n, _)| n.clone())
            .unwrap_or(game);
        out.push(crate::mods::ModFolder {
            what: format!("Mods ({how})"),
            location: std::path::PathBuf::from(idx.path(node, '\\')),
            game,
            how,
        });
    }
    let mut seen = HashSet::new();
    out.retain(|m| seen.insert(norm(&m.location.to_string_lossy())));
    out
}

/// Alegações das pastas de mods dentro da raiz analisada.
pub fn mod_claims(idx: &Index, root: &str, mods: &[crate::mods::ModFolder]) -> Vec<Claim> {
    mods.iter()
        .filter_map(|m| {
            let node = locate(idx, root, &m.location)?;
            Some(Claim {
                node,
                scope: Scope::Subtree,
                category: Category::Game,
                safety: Safety::DoNotModify,
                owner: Some(m.game.clone()),
                evidence: Evidence {
                    layer: Layer::Rule,
                    confidence: Confidence::Medium,
                    what: format!("{} de {}", m.what, m.game),
                    source: format!(
                        "pastas de mods conhecidas ({}), provisório até o pacote de regras",
                        m.how
                    ),
                },
            })
        })
        .collect()
}

/// Jogos conhecidos (launchers e sem launcher) para ligar os saves.
pub fn known_games(
    idx: &Index,
    root: &str,
    found: &Found,
    loose: &[LooseGame],
) -> Vec<crate::saves::Known> {
    let mut out: Vec<crate::saves::Known> = found
        .games
        .iter()
        .filter(|g| g.kind == Kind::Game)
        .map(|g| {
            let folder = g
                .location
                .to_string_lossy()
                .rsplit('\\')
                .next()
                .unwrap_or_default()
                .to_owned();
            // Projeto Unreal, se a pasta do jogo estiver na análise.
            let project = locate(idx, root, &g.location).and_then(|n| {
                crate::engines::detect_at(idx, n)
                    .or_else(|| {
                        idx.children(n)
                            .find_map(|c| crate::engines::detect_at(idx, c))
                    })
                    .and_then(|d| d.project)
            });
            crate::saves::Known {
                name: g.name.clone(),
                folder,
                project,
            }
        })
        .collect();
    out.extend(loose.iter().map(|g| crate::saves::Known {
        name: g.name.clone(),
        folder: g.name.clone(),
        project: g.project.clone(),
    }));
    out
}

/// Alegações dos saves que ficam dentro da raiz analisada.
pub fn save_claims(idx: &Index, root: &str, saves: &[crate::saves::Save]) -> Vec<Claim> {
    saves
        .iter()
        .filter_map(|s| {
            let node = locate(idx, root, &s.location)?;
            Some(Claim {
                node,
                scope: Scope::Subtree,
                category: Category::Game,
                safety: Safety::DoNotModify,
                owner: Some(s.game.clone()),
                evidence: Evidence {
                    layer: Layer::Heuristic,
                    confidence: Confidence::Medium,
                    what: format!(
                        "Saves e configurações de {}: guarde uma cópia antes de mexer",
                        s.game
                    ),
                    source: format!("pasta com o nome do jogo em {}", s.how),
                },
            })
        })
        .collect()
}

fn within(idx: &Index, node: NodeId, set: &HashSet<NodeId>) -> bool {
    let mut cur = Some(node);
    while let Some(c) = cur {
        if set.contains(&c) {
            return true;
        }
        cur = idx.parent(c);
    }
    false
}

/// Tudo o que as fontes dizem sobre a raiz `root`: proteções embutidas,
/// jogos de launchers, programas e jogos sem launcher (motor e Game Bar).
/// Autoproteção (ADR 0004 e 0017): a pasta do próprio programa (com a dos
/// dados, que fica dentro dela) nunca é sugerida para limpeza, cópia ou Lixeira.
pub fn self_claims(idx: &Index, root: &str) -> Vec<Claim> {
    let Some(pasta) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(Path::to_path_buf))
    else {
        return Vec::new();
    };
    locate(idx, root, &pasta)
        .map(|n| Claim {
            node: n,
            scope: Scope::Subtree,
            category: Category::Program,
            safety: Safety::Protected,
            owner: Some("Intelligent Disk Analyzer".into()),
            evidence: Evidence {
                layer: Layer::BuiltIn,
                confidence: Confidence::High,
                what: "O próprio Intelligent Disk Analyzer e os dados dele".into(),
                source: "proteção embutida: pasta do programa em execução".into(),
            },
        })
        .into_iter()
        .collect()
}

pub fn all(src: &dyn Sources, idx: &Index, root: &str) -> Outcome {
    let ctx = crate::context(src, root);
    let mut claims = builtin::claims(idx, &ctx);
    // Pacote de regras embutido: "grande, mas esperado", runtimes e SDKs,
    // desenvolvimento e caches (ADR 0005).
    claims.extend(ida_rules::claims(idx, &ctx, &ida_rules::active()));
    claims.extend(self_claims(idx, root));
    // Jogos antes dos programas: num empate no mesmo item (o Steam cria
    // entradas de desinstalação para cada jogo), o jogo vence.
    let found = games::find(src);
    claims.extend(game_claims(idx, root, &found));
    let launcher_nodes: HashSet<NodeId> = found
        .games
        .iter()
        .filter_map(|g| locate(idx, root, &g.location))
        .chain(
            found
                .libraries
                .iter()
                .filter_map(|l| locate(idx, root, &l.location)),
        )
        .collect();
    let (mut progs, st) = programs::installed(src);
    // A entrada de desinstalação de um jogo (Steam, Riot...) não vira um
    // "programa" dentro da pasta do jogo: o jogo já explica a pasta.
    let games: Vec<String> = found
        .games
        .iter()
        .map(|g| norm(&g.location.to_string_lossy()))
        .collect();
    progs.retain(|p| {
        let Some(l) = &p.location else {
            return true;
        };
        let l = norm(&l.to_string_lossy());
        !games
            .iter()
            .any(|g| l == *g || l.starts_with(&format!("{g}\\")))
    });
    let pkgs = programs::packages(src);
    let program = program_claims(idx, root, &progs, &pkgs);
    let program_nodes: HashSet<NodeId> = program.iter().map(|c| c.node).collect();

    // Jogos sem launcher: assinatura de motor e Game Bar, fora das pastas
    // de launchers. Na mesma pasta de um programa, é "jogo com desinstalador
    // próprio" (não recomendado modificar); senão, revisar.
    let mut loose: Vec<LooseGame> = Vec::new();
    for d in crate::engines::detect(idx) {
        if within(idx, d.node, &launcher_nodes) {
            continue;
        }
        loose.push(LooseGame {
            node: d.node,
            name: idx.name(d.node).to_owned(),
            via: format!("motor {} ({})", d.engine.name(), d.evidence),
            uninstaller: within(idx, d.node, &program_nodes),
            project: d.project,
        });
    }
    for r in crate::gamebar::recognized(src) {
        let Some(node) = locate(idx, root, &r.root) else {
            continue;
        };
        if within(idx, node, &launcher_nodes) {
            continue;
        }
        // Mesma pasta já achada pelo motor: um jogo só, com as duas origens.
        if let Some(g) = loose.iter_mut().find(|g| g.node == node) {
            g.via.push_str(" e reconhecido pelo Windows (Game Bar)");
            continue;
        }
        loose.push(LooseGame {
            node,
            name: idx.name(node).to_owned(),
            via: format!(
                "reconhecido pelo Windows como jogo (Game Bar: {})",
                r.source
            ),
            uninstaller: within(idx, node, &program_nodes),
            project: None,
        });
    }
    for g in &loose {
        let (safety, tail) = if g.uninstaller {
            (
                Safety::DoNotModify,
                ". Tem desinstalador próprio: remova por ele",
            )
        } else {
            (Safety::Review, "")
        };
        claims.push(Claim {
            node: g.node,
            scope: Scope::Subtree,
            category: Category::Game,
            safety,
            owner: Some(g.name.clone()),
            evidence: Evidence {
                layer: Layer::Heuristic,
                confidence: Confidence::Medium,
                what: format!("Parece um jogo instalado sem launcher: {}{tail}", g.name),
                source: g.via.clone(),
            },
        });
    }
    // Programa e jogo na mesma pasta: a categoria é jogo (a heurística de
    // jogo é mais específica que "programa"), a segurança, a do programa.
    let loose_nodes: HashSet<NodeId> = loose.iter().map(|g| g.node).collect();
    for c in program {
        if loose_nodes.contains(&c.node) {
            // A cópia como jogo vem antes e vence o empate; a original fica
            // para quando o usuário disser que não é um jogo.
            claims.push(Claim {
                category: Category::Game,
                ..c.clone()
            });
        }
        claims.push(c);
    }
    let saves = crate::saves::find(src, &known_games(idx, root, &found, &loose));
    claims.extend(save_claims(idx, root, &saves));
    let installed: Vec<(String, std::path::PathBuf)> = found
        .games
        .iter()
        .filter(|g| g.kind == Kind::Game)
        .map(|g| (g.name.clone(), g.location.clone()))
        .chain(loose.iter().map(|g| {
            (
                g.name.clone(),
                std::path::PathBuf::from(idx.path(g.node, '\\')),
            )
        }))
        .collect();
    let mods = find_mods(src, idx, &installed);
    claims.extend(mod_claims(idx, root, &mods));
    Outcome {
        claims,
        ctx,
        stats: st,
        found,
        loose,
        saves,
        mods,
    }
}

/// Confirmação do usuário para um item: `true` é jogo, `false` não é.
/// "Não é um jogo" retira as alegações de jogo naquele item (de launcher ou
/// heurística, nunca as proteções embutidas) e mantém o que mais se sabe
/// dele (ex.: continua Programa se houver entrada de desinstalação).
pub fn with_user_marks(idx: &Index, base: &[Claim], marks: &[(NodeId, bool)]) -> Vec<Claim> {
    let not_game: HashSet<NodeId> = marks.iter().filter(|m| !m.1).map(|m| m.0).collect();
    let mut out: Vec<Claim> = base
        .iter()
        .filter(|c| {
            !(not_game.contains(&c.node)
                && c.category == Category::Game
                && c.evidence.layer != Layer::BuiltIn)
        })
        .cloned()
        .collect();
    for &(node, game) in marks {
        if (node as usize) >= idx.len() {
            continue;
        }
        let category = if game {
            Category::Game
        } else {
            out.iter()
                .filter(|c| c.node == node)
                .min_by(|a, b| {
                    a.evidence
                        .layer
                        .cmp(&b.evidence.layer)
                        .then(b.evidence.confidence.cmp(&a.evidence.confidence))
                })
                .map(|c| c.category)
                .unwrap_or(Category::Unknown)
        };
        out.push(Claim {
            node,
            scope: Scope::Subtree,
            category,
            safety: Safety::Review,
            owner: game.then(|| idx.name(node).to_owned()),
            evidence: Evidence {
                layer: Layer::User,
                confidence: Confidence::High,
                what: if game {
                    "Você marcou como jogo".into()
                } else {
                    "Você marcou que não é um jogo".into()
                },
                source: "sua confirmação (pasta de dados: anotacoes)".into(),
            },
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::programs::UNINSTALL_KEY;
    use crate::{Hive, Memory, Value, View};
    use ida_index::{flags, EntryMeta, IndexBuilder};

    fn index() -> Index {
        let mut b = IndexBuilder::new(0, "C:");
        for (key, parent, name) in [
            (1, 0, "Program Files"),
            (2, 1, "Mozilla Firefox"),
            (3, 2, "firefox.exe"),
            (4, 1, "WindowsApps"),
            (5, 4, "Microsoft.Calc_1_x64__z"),
            (6, 0, "Windows"),
            (7, 1, "Common Files"),
            (8, 7, "Microsoft Shared"),
            (9, 1, "nodejs"),
            (10, 1, "NVIDIA Corporation"),
            (11, 1, "dotnet"),
            (12, 1, "BraveSoftware"),
            (13, 12, "Brave-Browser"),
            (14, 13, "Application"),
        ] {
            b.push(
                name,
                EntryMeta {
                    key,
                    parent_key: parent,
                    flags: flags::DIR,
                    ..Default::default()
                },
            );
        }
        b.finish()
    }

    #[test]
    fn locate_inside_the_scanned_root() {
        let idx = index();
        let ff = idx.lookup(["Program Files", "Mozilla Firefox"]);
        assert_eq!(
            locate(
                &idx,
                r"C:\",
                Path::new(r"c:\program files\MOZILLA FIREFOX\")
            ),
            ff
        );
        assert_eq!(
            locate(&idx, "C:", Path::new(r"C:\Program Files\Mozilla Firefox")),
            ff
        );
        assert_eq!(locate(&idx, r"C:\", Path::new(r"C:\")), Some(Index::ROOT));
        assert_eq!(
            locate(&idx, r"C:\", Path::new(r"D:\Program Files\Mozilla Firefox")),
            None
        );
        assert_eq!(
            locate(&idx, r"C:\", Path::new(r"C:\Program Files\Nada")),
            None
        );
        assert_eq!(
            locate(&idx, r"C:\Program", Path::new(r"C:\Program Files")),
            None,
            "prefixo de nome não vale"
        );
    }

    #[test]
    fn programs_are_classified_and_protections_still_win() {
        let idx = index();
        let k = |s: &str| format!(r"{UNINSTALL_KEY}\{s}");
        let m = Memory::new()
            .var("SystemDrive", "C:")
            .key(
                Hive::LocalMachine,
                View::Native,
                &k("Firefox"),
                &[
                    ("DisplayName", Value::Text("Mozilla Firefox".into())),
                    ("Publisher", Value::Text("Mozilla".into())),
                    (
                        "InstallLocation",
                        Value::Text(r"C:\Program Files\Mozilla Firefox".into()),
                    ),
                ],
            )
            .key(
                Hive::LocalMachine,
                View::Native,
                &k("Maligno"),
                &[
                    (
                        "DisplayName",
                        Value::Text("Diz que é dono do Windows".into()),
                    ),
                    ("InstallLocation", Value::Text(r"C:\Windows".into())),
                ],
            )
            .key(
                Hive::CurrentUser,
                View::Native,
                &format!(r"{}\Microsoft.Calc_1_x64__z", programs::PACKAGES_KEY),
                &[(
                    "PackageRootFolder",
                    Value::Text(r"C:\Program Files\WindowsApps\Microsoft.Calc_1_x64__z".into()),
                )],
            );
        let o = all(&m, &idx, r"C:\");
        let (claims, ctx, st) = (o.claims, o.ctx, o.stats);
        assert!(ctx.system_volume);
        assert_eq!(
            st.rejected_broad, 1,
            "C:\\Windows não vira pasta de programa"
        );
        let cl = ida_classify::classify(&idx, claims);
        let v = |p: &[&str]| cl.verdict(&idx, idx.lookup(p.iter().copied()).unwrap());
        let ff = v(&["Program Files", "Mozilla Firefox", "firefox.exe"]);
        assert_eq!(
            (ff.category, ff.safety),
            (Category::Program, Safety::DoNotModify)
        );
        assert_eq!(ff.owner.as_deref(), Some("Mozilla Firefox"));
        assert!(ff.reasons[0].source.contains("InstallLocation"));
        let calc = v(&["Program Files", "WindowsApps", "Microsoft.Calc_1_x64__z"]);
        assert_eq!(calc.category, Category::Program);
        assert_eq!(calc.owner.as_deref(), Some("Calc"));
        assert_eq!(
            calc.safety,
            Safety::Protected,
            "WindowsApps continua protegida"
        );
        assert_eq!(v(&["Windows"]).category, Category::System);
    }

    #[test]
    fn folders_linked_by_program_or_publisher_name() {
        let idx = index();
        let prog = |name: &str, publisher: Option<&str>| Program {
            name: name.into(),
            publisher: publisher.map(str::to_owned),
            version: None,
            location: None,
            inferred: false,
            msi: true,
            component: false,
            estimated: None,
            key: format!(r"HKLM\X\{name}"),
            location_from: "",
            uninstaller: String::new(),
        };
        let progs = [
            prog("Node.js 20.11.0 (x64)", Some("Node.js Foundation")),
            prog("NVIDIA Graphics Driver 551.23", Some("NVIDIA Corporation")),
            prog("NVIDIA PhysX", Some("NVIDIA Corporation")),
            prog("Sem pasta", Some("Ninguém")),
        ];
        let cl = ida_classify::classify(&idx, program_claims(&idx, r"C:\", &progs, &[]));
        let v = |p: &[&str]| cl.verdict(&idx, idx.lookup(p.iter().copied()).unwrap());
        let node = v(&["Program Files", "nodejs"]);
        assert_eq!(
            (node.category, node.reasons[0].confidence),
            (Category::Program, Confidence::Medium)
        );
        assert_eq!(node.owner.as_deref(), Some("Node.js 20.11.0 (x64)"));
        let nv = v(&["Program Files", "NVIDIA Corporation"]);
        assert_eq!(nv.owner.as_deref(), Some("NVIDIA Corporation"));
        assert!(nv.reasons[0].what.contains("NVIDIA Graphics Driver"));
        assert_eq!(
            v(&["Program Files", "Common Files"]).category,
            Category::Unknown,
            "pasta ampla não é ligada"
        );
        assert_eq!(publisher_key("Brave Software Inc."), "bravesoftware");
        let mut brave = prog("Brave", Some("Autores do Brave"));
        brave.location = Some(r"C:\Program Files\BraveSoftware\Brave-Browser\Application".into());
        let cl = ida_classify::classify(&idx, program_claims(&idx, r"C:\", &[brave], &[]));
        let v = |p: &[&str]| cl.verdict(&idx, idx.lookup(p.iter().copied()).unwrap());
        let app = v(&[
            "Program Files",
            "BraveSoftware",
            "Brave-Browser",
            "Application",
        ]);
        assert_eq!(
            (app.owner.as_deref(), app.reasons[0].confidence),
            (Some("Brave"), Confidence::High)
        );
        let pasta = v(&["Program Files", "BraveSoftware"]);
        assert_eq!(
            (pasta.category, pasta.reasons[0].confidence),
            (Category::Program, Confidence::Medium)
        );
        assert!(pasta.reasons[0].what.contains("Brave"));
        assert_eq!(
            name_key("Microsoft Visual C++ 2022 X64 Minimum Runtime - 14.38"),
            "microsoftvisualcminimumruntime"
        );
    }

    #[test]
    fn a_game_explains_its_folder_better_than_its_uninstall_entry() {
        let mut b = ida_index::IndexBuilder::new(0, "C:");
        for (key, parent, name) in [
            (1, 0, "Riot Games"),
            (2, 1, "VALORANT"),
            (3, 2, "live"),
            (4, 3, "x.exe"),
        ] {
            b.push(
                name,
                ida_index::EntryMeta {
                    key,
                    parent_key: parent,
                    flags: ida_index::flags::DIR,
                    ..Default::default()
                },
            );
        }
        let idx = b.finish();
        let m = Memory::new()
            .var("ProgramData", r"C:\ProgramData")
            .var("SystemDrive", "C:")
            .file(
                r"C:\ProgramData\Riot Games\Metadata\valorant.live\valorant.live.product_settings.yaml",
                "product_install_full_path: \"C:/Riot Games/VALORANT/live\"\nshortcut_name: \"VALORANT.lnk\"\n",
            )
            .key(Hive::LocalMachine, View::Native, &format!(r"{UNINSTALL_KEY}\Riot Game valorant.live"), &[
                ("DisplayName", Value::Text("VALORANT".into())),
                ("InstallLocation", Value::Text("C:/Riot Games/VALORANT/live".into())),
            ]);
        let claims = all(&m, &idx, r"C:\").claims;
        let cl = ida_classify::classify(&idx, claims);
        let v = cl.verdict(
            &idx,
            idx.lookup(["Riot Games", "VALORANT", "live", "x.exe"])
                .unwrap(),
        );
        assert_eq!(v.category, Category::Game);
        assert_eq!(v.inherited_from, idx.lookup(["Riot Games", "VALORANT"]));
        assert!(v.reasons[0].what.contains("Riot Client"));
    }

    fn loose_index() -> Index {
        let mut b = ida_index::IndexBuilder::new(0, "D:");
        for (key, parent, name, dir) in [
            (1, 0, "Indie", true),
            (2, 1, "Indie.exe", false),
            (3, 1, "Indie_Data", true),
            (4, 1, "UnityPlayer.dll", false),
            (10, 0, "Instalado", true),
            (11, 10, "Jogo.exe", false),
            (12, 10, "Jogo_Data", true),
            (13, 10, "UnityPlayer.dll", false),
            (20, 0, "SteamLibrary", true),
            (21, 20, "steamapps", true),
            (22, 21, "common", true),
            (23, 22, "Steam Unity", true),
            (24, 23, "S.exe", false),
            (25, 23, "S_Data", true),
            (26, 23, "UnityPlayer.dll", false),
        ] {
            b.push(
                name,
                ida_index::EntryMeta {
                    key,
                    parent_key: parent,
                    flags: if dir { ida_index::flags::DIR } else { 0 },
                    ..Default::default()
                },
            );
        }
        b.finish()
    }

    #[test]
    fn games_without_launcher_and_user_marks() {
        let idx = loose_index();
        let acf = "\"AppState\" { \"appid\" \"7\" \"name\" \"Steam Unity\" \"installdir\" \"Steam Unity\" }";
        let m = Memory::new()
            .key(
                Hive::CurrentUser,
                View::Native,
                r"Software\Valve\Steam",
                &[("SteamPath", Value::Text(r"D:\SteamLibrary".into()))],
            )
            .file(r"D:\SteamLibrary\steamapps\appmanifest_7.acf", acf)
            .key(
                Hive::LocalMachine,
                View::Native,
                &format!(r"{UNINSTALL_KEY}\Jogo"),
                &[
                    ("DisplayName", Value::Text("Jogo Instalado".into())),
                    ("InstallLocation", Value::Text(r"D:\Instalado".into())),
                ],
            );
        let o = all(&m, &idx, r"D:\");
        let names: Vec<(&str, bool)> = o
            .loose
            .iter()
            .map(|g| (g.name.as_str(), g.uninstaller))
            .collect();
        assert_eq!(
            names,
            [("Indie", false), ("Instalado", true)],
            "o do Steam não entra"
        );
        let cl = ida_classify::classify(&idx, o.claims.clone());
        let v = |p: &[&str]| cl.verdict(&idx, idx.lookup(p.iter().copied()).unwrap());
        let indie = v(&["Indie", "Indie.exe"]);
        assert_eq!(
            (indie.category, indie.safety),
            (Category::Game, Safety::Review)
        );
        assert_eq!(indie.reasons[0].confidence, Confidence::Medium);
        let inst = v(&["Instalado"]);
        assert_eq!(
            (inst.category, inst.safety),
            (Category::Game, Safety::DoNotModify)
        );
        let steam = v(&["SteamLibrary", "steamapps", "common", "Steam Unity"]);
        assert_eq!(
            steam.reasons[0].layer,
            Layer::Provider,
            "o Steam explica, não a heurística"
        );

        // "Não é um jogo" desfaz a heurística; "é um jogo" vale com confiança alta.
        let indie_n = idx.lookup(["Indie"]).unwrap();
        let marked = with_user_marks(&idx, &o.claims, &[(indie_n, false)]);
        let cl = ida_classify::classify(&idx, marked);
        assert_eq!(cl.verdict(&idx, indie_n).category, Category::Unknown);
        // No jogo com desinstalador, "não é jogo" deixa o programa.
        let inst_n = idx.lookup(["Instalado"]).unwrap();
        let cl = ida_classify::classify(&idx, with_user_marks(&idx, &o.claims, &[(inst_n, false)]));
        let v = cl.verdict(&idx, inst_n);
        assert_eq!(
            (v.category, v.safety),
            (Category::Program, Safety::DoNotModify)
        );
        // Vale também contra o launcher.
        let su = idx
            .lookup(["SteamLibrary", "steamapps", "common", "Steam Unity"])
            .unwrap();
        let cl = ida_classify::classify(&idx, with_user_marks(&idx, &o.claims, &[(su, false)]));
        assert_ne!(cl.verdict(&idx, su).category, Category::Game);
        let sl = idx.lookup(["SteamLibrary"]).unwrap();
        let marked = with_user_marks(&idx, &o.claims, &[(sl, true)]);
        let cl = ida_classify::classify(&idx, marked);
        let v = cl.verdict(&idx, sl);
        assert_eq!(
            (v.category, v.reasons[0].layer),
            (Category::Game, Layer::User)
        );
    }
}
