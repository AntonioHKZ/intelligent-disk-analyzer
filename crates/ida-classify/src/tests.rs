use ida_index::{flags, EntryMeta, Index, IndexBuilder};

use crate::builtin::{self, Context};
use crate::*;

fn build(entries: &[(u64, u64, &str, bool)]) -> Index {
    let mut b = IndexBuilder::new(0, "C:");
    for &(key, parent, name, dir) in entries {
        b.push(
            name,
            EntryMeta {
                key,
                parent_key: parent,
                flags: if dir { flags::DIR } else { 0 },
                logical: 10,
                allocated: 10,
                ..Default::default()
            },
        );
    }
    b.finish()
}

fn ev(layer: Layer, confidence: Confidence, what: &str) -> Evidence {
    Evidence {
        layer,
        confidence,
        what: what.into(),
        source: "teste".into(),
    }
}

fn c(node: NodeId, scope: Scope, cat: Category, s: Safety, e: Evidence) -> Claim {
    Claim {
        node,
        scope,
        category: cat,
        safety: s,
        owner: None,
        evidence: e,
    }
}

fn system_volume() -> Index {
    build(&[
        (1, 0, "Windows", true),
        (2, 1, "System32", true),
        (3, 2, "kernel32.dll", false),
        (4, 0, "Program Files", true),
        (5, 4, "Jogo", true),
        (6, 5, "jogo.exe", false),
        (7, 4, "WindowsApps", true),
        (8, 0, "Users", true),
        (9, 8, "ana", true),
        (10, 9, "AppData", true),
        (11, 9, "NTUSER.DAT", false),
        (12, 8, "bruno", true),
        (13, 8, "Public", true),
        (14, 0, "pagefile.sys", false),
        (15, 0, "Dados", true),
        (16, 15, "foto.jpg", false),
        (17, 0, "$Recycle.Bin", true),
    ])
}

fn ctx() -> Context {
    Context {
        volume_root: true,
        system_volume: true,
        current_user: Some("Ana".into()),
    }
}

#[test]
fn builtin_protections_on_the_system_volume() {
    let idx = system_volume();
    let cl = classify(&idx, builtin::claims(&idx, &ctx()));
    let v = |p: &[&str]| cl.verdict(&idx, idx.lookup(p.iter().copied()).unwrap());
    assert_eq!(
        v(&["Windows", "System32", "kernel32.dll"]).safety,
        Safety::Protected
    );
    assert_eq!(
        v(&["Windows", "System32"]).inherited_from,
        idx.lookup(["Windows"])
    );
    // A pasta Arquivos de Programas é protegida; os programas dentro, não (ainda).
    assert_eq!(v(&["Program Files"]).safety, Safety::Protected);
    assert_eq!(v(&["Program Files", "Jogo"]).category, Category::Unknown);
    assert_eq!(
        v(&["Program Files", "WindowsApps"]).safety,
        Safety::Protected
    );
    assert_eq!(v(&["Users", "ana"]).category, Category::UserData);
    assert_eq!(v(&["Users", "ana", "AppData"]).safety, Safety::DoNotModify);
    assert_eq!(v(&["Users", "ana", "NTUSER.DAT"]).safety, Safety::Protected);
    assert_eq!(
        v(&["Users", "bruno"]).safety,
        Safety::Protected,
        "outro usuário"
    );
    assert_eq!(v(&["Users", "Public"]).safety, Safety::Protected);
    assert_eq!(v(&["pagefile.sys"]).safety, Safety::Protected);
    assert_eq!(v(&["$Recycle.Bin"]).safety, Safety::Protected);
    let d = v(&["Dados", "foto.jpg"]);
    assert_eq!((d.category, d.safety), (Category::Unknown, Safety::Review));
}

#[test]
fn other_volumes_and_folders_get_fewer_protections() {
    let idx = system_volume();
    let dados = Context {
        system_volume: false,
        ..ctx()
    };
    let cl = classify(&idx, builtin::claims(&idx, &dados));
    let w = idx.lookup(["Windows"]).unwrap();
    assert_eq!(
        cl.verdict(&idx, w).category,
        Category::Unknown,
        "Windows só na unidade do sistema"
    );
    let pf = idx.lookup(["pagefile.sys"]).unwrap();
    assert_eq!(
        cl.verdict(&idx, pf).safety,
        Safety::Protected,
        "paginação em qualquer unidade"
    );
    let pasta = Context {
        volume_root: false,
        ..ctx()
    };
    assert!(
        builtin::claims(&idx, &pasta).is_empty(),
        "pasta analisada não é raiz"
    );
}

#[test]
fn nothing_below_a_protected_subtree_is_loosened() {
    let idx = system_volume();
    let jogo = idx.lookup(["Windows", "System32"]).unwrap();
    let mut claims = builtin::claims(&idx, &ctx());
    claims.push(c(
        jogo,
        Scope::Subtree,
        Category::Game,
        Safety::Movable,
        ev(Layer::Provider, Confidence::High, "Steam diz que é um jogo"),
    ));
    let cl = classify(&idx, claims);
    let k = idx.lookup(["Windows", "System32", "kernel32.dll"]).unwrap();
    let v = cl.verdict(&idx, k);
    assert_eq!(
        v.category,
        Category::Game,
        "a alegação mais próxima dá a categoria"
    );
    assert_eq!(
        v.safety,
        Safety::Protected,
        "mas não afrouxa a proteção de cima"
    );
    assert!(v.reasons[0].what.starts_with("Dentro de um item protegido"));
}

#[test]
fn precedence_and_strictest_safety_on_the_same_item() {
    let idx = system_volume();
    let j = idx.lookup(["Dados"]).unwrap();
    let cl = classify(
        &idx,
        vec![
            c(
                j,
                Scope::Subtree,
                Category::Game,
                Safety::Movable,
                ev(Layer::Heuristic, Confidence::Medium, "parece Unity"),
            ),
            c(
                j,
                Scope::Subtree,
                Category::Program,
                Safety::DoNotModify,
                ev(Layer::Provider, Confidence::High, "desinstalação"),
            ),
            c(
                j,
                Scope::Subtree,
                Category::Game,
                Safety::Movable,
                ev(Layer::User, Confidence::High, "você disse que é jogo"),
            ),
        ],
    );
    let v = cl.verdict(&idx, j);
    assert_eq!(
        v.category,
        Category::Game,
        "a confirmação do usuário vence o provedor"
    );
    assert_eq!(v.safety, Safety::DoNotModify, "a mais restritiva");
    assert_eq!(v.reasons.len(), 3);
    assert_eq!(v.reasons[0].layer, Layer::User);
}

#[test]
fn movable_needs_strong_evidence_and_a_plain_item() {
    let mut b = IndexBuilder::new(0, "D:");
    for (key, name, f) in [(1, "a", 0), (2, "b", 0), (3, "c", flags::CLOUD)] {
        b.push(
            name,
            EntryMeta {
                key,
                parent_key: 0,
                flags: flags::DIR | f,
                ..Default::default()
            },
        );
    }
    let idx = b.finish();
    let n = |s| idx.lookup([s]).unwrap();
    let cl = classify(
        &idx,
        vec![
            c(
                n("a"),
                Scope::Subtree,
                Category::Game,
                Safety::Movable,
                ev(Layer::Provider, Confidence::High, "Steam"),
            ),
            c(
                n("b"),
                Scope::Subtree,
                Category::Game,
                Safety::Movable,
                ev(Layer::Heuristic, Confidence::Medium, "Unity"),
            ),
            c(
                n("c"),
                Scope::Subtree,
                Category::Game,
                Safety::Movable,
                ev(Layer::Provider, Confidence::High, "Steam"),
            ),
        ],
    );
    assert_eq!(cl.verdict(&idx, n("a")).safety, Safety::Movable);
    assert_eq!(
        cl.verdict(&idx, n("b")).safety,
        Safety::Review,
        "confiança média"
    );
    assert_eq!(cl.verdict(&idx, n("c")).safety, Safety::Review, "na nuvem");
}

#[test]
fn node_scope_does_not_spread_and_invalid_nodes_are_unknown() {
    let idx = system_volume();
    let pf = idx.lookup(["Program Files"]).unwrap();
    let cl = classify(
        &idx,
        vec![
            c(
                pf,
                Scope::Node,
                Category::System,
                Safety::Protected,
                ev(Layer::BuiltIn, Confidence::High, "pasta"),
            ),
            c(
                pf,
                Scope::Subtree,
                Category::Program,
                Safety::Review,
                ev(Layer::Rule, Confidence::Medium, "programas"),
            ),
            c(
                u32::MAX,
                Scope::Subtree,
                Category::Game,
                Safety::Movable,
                ev(Layer::User, Confidence::High, "x"),
            ),
        ],
    );
    assert_eq!(cl.anchors(), 2);
    let v = cl.verdict(&idx, pf);
    assert_eq!(
        (v.category, v.safety),
        (Category::System, Safety::Protected)
    );
    let jogo = idx.lookup(["Program Files", "Jogo"]).unwrap();
    let v = cl.verdict(&idx, jogo);
    assert_eq!((v.category, v.safety), (Category::Program, Safety::Review));
    assert_eq!(cl.verdict(&idx, u32::MAX).category, Category::Unknown);
}

/// Gerador pseudoaleatório determinístico (xorshift), para não depender de crate.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// Propriedade (ADR 0013): para árvores e alegações aleatórias, nada dentro de
/// uma proteção de subárvore sai sem ser Protegido, e "Pode ser movido" só
/// aparece com evidência alta num item sem nuvem, links ou acesso negado.
#[test]
fn property_protected_stays_protected() {
    const CATS: [Category; 8] = [
        Category::System,
        Category::Program,
        Category::Game,
        Category::SharedComponent,
        Category::UserData,
        Category::Cache,
        Category::Development,
        Category::Unknown,
    ];
    const SAFE: [Safety; 4] = [
        Safety::Movable,
        Safety::Review,
        Safety::DoNotModify,
        Safety::Protected,
    ];
    const LAYERS: [Layer; 5] = [
        Layer::BuiltIn,
        Layer::User,
        Layer::Provider,
        Layer::Rule,
        Layer::Heuristic,
    ];
    const CONF: [Confidence; 3] = [Confidence::Low, Confidence::Medium, Confidence::High];
    let mut rng = Rng(0x2545_F491_4F6C_DD1D);
    for round in 0..300 {
        let n = 2 + rng.below(120);
        let mut b = IndexBuilder::new(0, "X:");
        for key in 1..=n {
            let parent = rng.below(key); // pai sempre já existente: árvore
            let risky = [0, 0, 0, flags::CLOUD, flags::REPARSE, flags::ACCESS_DENIED]
                [rng.below(6) as usize];
            b.push(
                &format!("n{key}"),
                EntryMeta {
                    key,
                    parent_key: parent,
                    flags: flags::DIR | risky,
                    ..Default::default()
                },
            );
        }
        let idx = b.finish();
        let len = idx.len() as u64;
        let claims: Vec<Claim> = (0..rng.below(40))
            .map(|_| {
                c(
                    rng.below(len + 2) as NodeId, // às vezes inválido
                    if rng.below(3) == 0 {
                        Scope::Node
                    } else {
                        Scope::Subtree
                    },
                    CATS[rng.below(8) as usize],
                    SAFE[rng.below(4) as usize],
                    ev(
                        LAYERS[rng.below(5) as usize],
                        CONF[rng.below(3) as usize],
                        "x",
                    ),
                )
            })
            .collect();
        let protected_subtrees: Vec<NodeId> = claims
            .iter()
            .filter(|c| {
                c.scope == Scope::Subtree && c.safety == Safety::Protected && (c.node as u64) < len
            })
            .map(|c| c.node)
            .collect();
        let protected_nodes: Vec<NodeId> = claims
            .iter()
            .filter(|c| c.safety == Safety::Protected && (c.node as u64) < len)
            .map(|c| c.node)
            .collect();
        let cl = classify(&idx, claims);
        for id in 0..idx.len() as NodeId {
            let v = cl.verdict(&idx, id);
            let mut under = false;
            let mut cur = Some(id);
            while let Some(x) = cur {
                if protected_subtrees.contains(&x) {
                    under = true;
                }
                cur = idx.parent(x);
            }
            if under || protected_nodes.contains(&id) {
                assert_eq!(v.safety, Safety::Protected, "rodada {round}, nó {id}");
            }
            if v.safety == Safety::Movable {
                assert_eq!(
                    v.reasons[0].confidence,
                    Confidence::High,
                    "rodada {round}, nó {id}"
                );
                assert_eq!(
                    idx.flags(id) & (flags::CLOUD | flags::REPARSE | flags::ACCESS_DENIED),
                    0,
                    "rodada {round}, nó {id}"
                );
            }
        }
    }
}

fn owned(node: NodeId, scope: Scope, cat: Category, owner: Option<&str>) -> Claim {
    Claim {
        owner: owner.map(str::to_owned),
        ..c(
            node,
            scope,
            cat,
            Safety::Review,
            ev(Layer::Provider, Confidence::High, "x"),
        )
    }
}

#[test]
fn breakdown_matches_per_item_categories_and_blocks_do_not_repeat() {
    let idx = build(&[
        (1, 0, "Steam", true),
        (2, 1, "A", true),
        (3, 2, "a.bin", false),
        (4, 2, "cache", true),
        (5, 4, "c.bin", false),
        (6, 1, "B", true),
        (7, 6, "b.bin", false),
        (8, 1, "lib.txt", false),
        (9, 0, "Programas", true),
        (10, 9, "bin", true),
        (11, 10, "p.exe", false),
        (12, 0, "solto.txt", false),
        (13, 0, "pagefile.sys", false),
    ]);
    let at = |p: &[&str]| idx.lookup(p.iter().copied()).unwrap();
    let (steam, a, cache, b) = (
        at(&["Steam"]),
        at(&["Steam", "A"]),
        at(&["Steam", "A", "cache"]),
        at(&["Steam", "B"]),
    );
    let (prog, bin, page) = (
        at(&["Programas"]),
        at(&["Programas", "bin"]),
        at(&["pagefile.sys"]),
    );
    let cl = classify(
        &idx,
        vec![
            owned(steam, Scope::Subtree, Category::Game, None),
            owned(a, Scope::Subtree, Category::Game, Some("A · Steam")),
            owned(cache, Scope::Subtree, Category::Cache, None),
            owned(b, Scope::Subtree, Category::Game, Some("B · Steam")),
            owned(prog, Scope::Subtree, Category::Program, Some("P")),
            owned(bin, Scope::Subtree, Category::Program, Some("P")),
            owned(page, Scope::Node, Category::System, None),
        ],
    );
    let cats = cl.categories(&idx);
    for n in 0..idx.len() as NodeId {
        assert_eq!(
            cats[n as usize],
            cl.verdict(&idx, n).category,
            "{}",
            idx.name(n)
        );
    }
    // As duas contas concordam: somar o tamanho próprio de cada item pela
    // categoria dele dá o mesmo que a conta pelas âncoras.
    let mut by_item = [0u64; 8];
    for n in 0..idx.len() as NodeId {
        by_item[cats[n as usize].index()] += idx.own_size(n).1;
    }
    let br = cl.breakdown(&idx);
    assert_eq!(br.bytes, by_item);
    assert_eq!(
        br.bytes.iter().sum::<u64>(),
        idx.totals(Index::ROOT).allocated
    );
    assert_eq!(br.bytes[Category::Cache.index()], 20);
    assert_eq!(br.bytes[Category::System.index()], 10);
    // Blocos: os jogos e o cache, o programa uma vez; a biblioteca, que só
    // agrupa jogos, e a subpasta do mesmo programa ficam de fora.
    let mut got: Vec<NodeId> = br.blocks.iter().map(|b| b.node).collect();
    got.sort_unstable();
    let mut want = vec![a, cache, b, prog];
    want.sort_unstable();
    assert_eq!(got, want);
    assert!(br.blocks.windows(2).all(|w| w[0].bytes >= w[1].bytes));
    assert_eq!(
        Classification::default().breakdown(&idx).bytes[7],
        idx.totals(Index::ROOT).allocated
    );
}
