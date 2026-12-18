//! Cobertura da etapa 2 da Fase 3 nesta máquina: quantas pastas de primeiro
//! nível de Arquivos de Programas ganham dono pelas entradas de desinstalação
//! e pelos pacotes MSIX. Só lê.
//!
//! cargo test --release -p ida-core --test programas -- --ignored --nocapture

#![cfg(windows)]

use ida_classify::Category;
use ida_identify::{claims, programs, System};

use ida_scan::{scan, Backend, ScanControl, ScanOptions};

#[test]
#[ignore = "medição nesta máquina"]
fn pastas_de_programas_com_dono() {
    let t = std::time::Instant::now();
    let (progs, st) = programs::installed(&System);
    let pkgs = programs::packages(&System);
    println!(
        "leitura do Registro: {:.0} ms",
        t.elapsed().as_secs_f64() * 1e3
    );
    println!(
        "entradas com nome: {}  (atualizações ignoradas: {})",
        st.entries, st.updates_skipped
    );
    println!(
        "pasta declarada: {}  deduzida: {}  recusada por ser ampla: {}  sem pasta: {}",
        st.declared, st.inferred, st.rejected_broad, st.without_folder
    );
    println!(
        "componentes do sistema: {}",
        progs.iter().filter(|p| p.component).count()
    );
    println!("pacotes MSIX: {}", pkgs.len());
    let mostrar = std::env::var_os("IDA_MOSTRAR_NOMES").is_some();
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    for pasta in ["Program Files", "Program Files (x86)"] {
        let root = format!(r"{drive}\{pasta}");
        let o = scan(
            std::path::Path::new(&root),
            Backend::WinApi,
            &ScanOptions::default(),
            &ScanControl::default(),
        )
        .expect("análise");
        let idx = o.index;
        let c = claims::program_claims(&idx, &root, &progs, &pkgs);
        let cl = ida_classify::classify(&idx, c);
        let (mut com, mut sem, mut bytes_com, mut bytes_sem) = (0, 0, 0u64, 0u64);
        let (mut windows, mut bytes_windows) = (0, 0u64);
        for n in idx.children(0).filter(|&n| idx.is_dir(n)) {
            let v = cl.verdict(&idx, n);
            let b = idx.totals(n).allocated;
            // Cobertas pelas proteções embutidas quando a unidade inteira é analisada.
            let nome = idx.name(n);
            let do_windows = ida_classify::builtin::WINDOWS_PROGRAMS
                .iter()
                .chain(&[
                    "Common Files",
                    "Arquivos Comuns",
                    "WindowsApps",
                    "ModifiableWindowsApps",
                    "InstallShield Installation Information",
                ])
                .any(|w| w.eq_ignore_ascii_case(nome));
            if do_windows {
                windows += 1;
                bytes_windows += b;
                continue;
            }
            // Dono na própria pasta ou em alguma pasta logo abaixo (fabricante\produto).
            let abaixo = idx
                .children(n)
                .any(|f| cl.verdict(&idx, f).category != Category::Unknown);
            if v.category != Category::Unknown || abaixo {
                com += 1;
                bytes_com += b;
            } else {
                sem += 1;
                bytes_sem += b;
                if mostrar {
                    println!("    sem dono: {}", idx.name(n));
                }
            }
        }
        let gb = |b: u64| b as f64 / 1e9;
        println!(
            "{root}: {windows} do Windows ({:.1} GB), {com} com dono ({:.1} GB), {sem} sem dono ({:.1} GB)",
            gb(bytes_windows),
            gb(bytes_com),
            gb(bytes_sem)
        );
    }
}

/// Jogos dos launchers desta máquina e pastas de jogo sem manifesto.
#[test]
#[ignore = "medição nesta máquina"]
fn jogos_desta_maquina() {
    use ida_identify::games::{self, Launcher};
    use ida_identify::Sources;
    let t = std::time::Instant::now();
    let f = games::find(&System);
    println!(
        "leitura dos launchers: {:.0} ms",
        t.elapsed().as_secs_f64() * 1e3
    );
    for l in [
        Launcher::Steam,
        Launcher::Epic,
        Launcher::Gog,
        Launcher::Xbox,
        Launcher::Riot,
        Launcher::Ea,
        Launcher::Ubisoft,
        Launcher::BattleNet,
        Launcher::Amazon,
        Launcher::Itch,
    ] {
        let n = f.games.iter().filter(|g| g.launcher == l).count();
        let jogos = f
            .games
            .iter()
            .filter(|g| g.launcher == l && g.kind == games::Kind::Game)
            .count();
        let libs = f.libraries.iter().filter(|b| b.launcher == l).count();
        println!(
            "{:<16} {n} itens ({jogos} jogos) em {libs} bibliotecas",
            l.name()
        );
    }
    println!("problemas: {}", f.problems.len());
    let mostrar = std::env::var_os("IDA_MOSTRAR_NOMES").is_some();
    for p in &f.problems {
        if mostrar {
            println!("    {p}");
        }
    }
    // Pastas em steamapps\common sem manifesto: sobras de jogos desinstalados.
    for lib in f.libraries.iter().filter(|b| b.launcher == Launcher::Steam) {
        let common = lib.location.join("common");
        let dirs = System.list_dir(&common).unwrap_or_default();
        let sem: Vec<&String> = dirs
            .iter()
            .filter(|d| {
                !f.games.iter().any(|g| {
                    g.location
                        .to_string_lossy()
                        .to_lowercase()
                        .ends_with(&format!("\\common\\{}", d.to_lowercase()))
                })
            })
            .collect();
        println!(
            "biblioteca: {} pastas em common, {} sem manifesto",
            dirs.len(),
            sem.len()
        );
        if mostrar {
            for d in sem {
                println!("    sem manifesto: {d}");
            }
        }
    }
}

/// Assinaturas de motor em pastas desta máquina. As pastas vêm de
/// `IDA_PASTAS` ("jogo:C:\...;outro:D:\..."): "jogo" são pastas cujos
/// filhos são jogos conhecidos (para medir o acerto); "outro" não deveriam
/// ter jogos (para medir falsos positivos). Nenhum caminho fica no código.
#[test]
#[ignore = "medição nesta máquina"]
fn motores_desta_maquina() {
    use ida_identify::engines;
    let Ok(pastas) = std::env::var("IDA_PASTAS") else {
        println!("defina IDA_PASTAS");
        return;
    };
    let mostrar = std::env::var_os("IDA_MOSTRAR_NOMES").is_some();
    for item in pastas.split(';').filter(|s| !s.is_empty()) {
        let (tipo, pasta) = item.split_once(':').expect("tipo:pasta");
        let t = std::time::Instant::now();
        let Ok(o) = scan(
            std::path::Path::new(pasta),
            Backend::WinApi,
            &ScanOptions::default(),
            &ScanControl::default(),
        ) else {
            println!("{tipo}: não foi possível analisar");
            continue;
        };
        let idx = o.index;
        let achados = engines::detect(&idx);
        let filhos = idx.children(0).filter(|&n| idx.is_dir(n)).count();
        // Filhos diretos com assinatura em si ou abaixo.
        let com: usize = idx
            .children(0)
            .filter(|&n| idx.is_dir(n))
            .filter(|&n| {
                achados.iter().any(|d| {
                    let mut c = Some(d.node);
                    while let Some(x) = c {
                        if x == n {
                            return true;
                        }
                        c = idx.parent(x);
                    }
                    false
                })
            })
            .count();
        println!(
            "{tipo}: {} itens, {filhos} pastas no topo, {com} com assinatura, {} assinaturas ({:.0} ms)",
            idx.len(),
            achados.len(),
            t.elapsed().as_secs_f64() * 1e3
        );
        if mostrar {
            for d in &achados {
                println!("    {:<14} {}", d.engine.name(), idx.path(d.node, '\\'));
            }
        }
    }
}

/// Jogos reconhecidos pelo Windows (Game Bar) cujo executável ainda existe.
#[test]
#[ignore = "medição nesta máquina"]
fn gamebar_desta_maquina() {
    use ida_identify::gamebar;
    let r = gamebar::recognized(&System);
    println!("Game Bar: {} jogos com executável existente", r.len());
    if std::env::var_os("IDA_MOSTRAR_NOMES").is_some() {
        for g in &r {
            println!("    {}", g.root.display());
        }
    }
}

/// Saves ligados aos jogos desta máquina (launchers, Game Bar e motores das
/// pastas dos launchers).
#[test]
#[ignore = "medição nesta máquina"]
fn saves_desta_maquina() {
    use ida_identify::{games, saves};
    let f = games::find(&System);
    let mut known: Vec<saves::Known> = f
        .games
        .iter()
        .filter(|g| g.kind == games::Kind::Game)
        .map(|g| saves::Known {
            name: g.name.clone(),
            folder: g
                .location
                .to_string_lossy()
                .rsplit('\\')
                .next()
                .unwrap_or_default()
                .to_owned(),
            project: None,
        })
        .collect();
    for r in ida_identify::gamebar::recognized(&System) {
        let n = r
            .root
            .to_string_lossy()
            .rsplit('\\')
            .next()
            .unwrap_or_default()
            .to_owned();
        known.push(saves::Known {
            name: n.clone(),
            folder: n,
            project: None,
        });
    }
    // Projetos Unreal conhecidos pelas pastas desta máquina (IDA_PROJETOS="Nome=Projeto;...").
    if let Ok(p) = std::env::var("IDA_PROJETOS") {
        for par in p.split(';').filter(|s| !s.is_empty()) {
            if let Some((n, proj)) = par.split_once('=') {
                known.push(saves::Known {
                    name: n.into(),
                    folder: n.into(),
                    project: Some(proj.into()),
                });
            }
        }
    }
    let s = saves::find(&System, &known);
    println!(
        "saves ligados: {} (de {} jogos conhecidos)",
        s.len(),
        known.len()
    );
    if std::env::var_os("IDA_MOSTRAR_NOMES").is_some() {
        for x in &s {
            println!("    {:<28} {:<26} {}", x.game, x.how, x.location.display());
        }
    }
}

/// Mods dos jogos desta máquina: pastas conhecidas e gerenciadores de mods
/// numa pasta dada em `IDA_PASTA_MODS` (ex.: a pasta de dados de um gerenciador).
#[test]
#[ignore = "medição nesta máquina"]
fn mods_desta_maquina() {
    use ida_identify::{games, mods};
    let f = games::find(&System);
    let installed: Vec<(String, std::path::PathBuf)> = f
        .games
        .iter()
        .filter(|g| g.kind == games::Kind::Game)
        .map(|g| (g.name.clone(), g.location.clone()))
        .collect();
    let mostrar = std::env::var_os("IDA_MOSTRAR_NOMES").is_some();
    let k = mods::known(&System, &installed);
    println!("pastas de mods conhecidas: {}", k.len());
    if mostrar {
        for m in &k {
            println!("    {:<44} {:<34} {}", m.game, m.what, m.location.display());
        }
    }
    if let Ok(p) = std::env::var("IDA_PASTA_MODS") {
        let o = scan(
            std::path::Path::new(&p),
            Backend::WinApi,
            &ScanOptions::default(),
            &ScanControl::default(),
        )
        .expect("análise");
        let g = mods::managers_in_index(&o.index, Some(&System));
        println!("gerenciadores em {p}: {}", g.len());
        if mostrar {
            for (n, game, how) in &g {
                println!(
                    "    {:<44} {:<20} {:.1} GB",
                    game,
                    how,
                    o.index.totals(*n).allocated as f64 / 1e9
                );
            }
        }
    }
}

/// Regras do pacote embutido na unidade do Windows desta máquina: quantas
/// pastas cada grupo de regras marca e quanto ocupam.
#[test]
#[ignore = "medição nesta máquina"]
fn regras_desta_maquina() {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let root = format!("{drive}\\");
    let o = scan(
        std::path::Path::new(&root),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .expect("análise");
    let idx = o.index;
    let ctx = ida_identify::context(&System, &root);
    let t = std::time::Instant::now();
    let claims = ida_rules::claims(&idx, &ctx, &ida_rules::embedded());
    println!(
        "{} itens; regras aplicadas em {:.0} ms",
        idx.len(),
        t.elapsed().as_secs_f64() * 1e3
    );
    let mut grupos: std::collections::BTreeMap<String, (usize, u64)> = Default::default();
    for c in &claims {
        let id = c.evidence.source.split(' ').nth(1).unwrap_or("").to_owned();
        let grupo = id.split('-').next().unwrap_or("").to_owned();
        let e = grupos.entry(grupo).or_default();
        e.0 += 1;
        e.1 += idx.totals(c.node).allocated;
    }
    for (g, (n, b)) in &grupos {
        println!("{g:<10} {n:>4} pastas  {:>7.2} GB", *b as f64 / 1e9);
    }
    if std::env::var_os("IDA_MOSTRAR_NOMES").is_some() {
        for c in &claims {
            println!(
                "    {:<36} {:>8.2} GB  {}",
                c.evidence.source.split(' ').nth(1).unwrap_or(""),
                idx.totals(c.node).allocated as f64 / 1e9,
                idx.path(c.node, '\\')
            );
        }
    }
}

/// Regras de nome (projetos) numa pasta dada em `IDA_PASTA_PROJETOS`.
#[test]
#[ignore = "medição nesta máquina"]
fn regras_em_projetos() {
    let Ok(p) = std::env::var("IDA_PASTA_PROJETOS") else {
        return;
    };
    let o = scan(
        std::path::Path::new(&p),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .expect("análise");
    let ctx = ida_classify::builtin::Context::default();
    for c in ida_rules::claims(&o.index, &ctx, &ida_rules::embedded()) {
        println!(
            "    {:<20} {:>7.2} GB  {}",
            c.evidence.source.split(' ').nth(1).unwrap_or(""),
            o.index.totals(c.node).allocated as f64 / 1e9,
            o.index.path(c.node, '\\')
        );
    }
}

/// Espaço por categoria na unidade do Windows desta máquina (Painel, etapa 7):
/// `cargo test --release -p ida-core --test programas categorias -- --ignored --nocapture`.
#[test]
#[ignore = "medição nesta máquina"]
fn categorias_desta_maquina() {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let root = format!("{drive}\\");
    let o = scan(
        std::path::Path::new(&root),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .expect("análise");
    let idx = o.index;
    let t = std::time::Instant::now();
    let (cl, _) = ida_core::session::classify_index(&idx, std::path::Path::new(&root));
    println!(
        "{} itens; classificação em {:.2} s",
        idx.len(),
        t.elapsed().as_secs_f64()
    );
    let t = std::time::Instant::now();
    let cats = cl.categories(&idx);
    let t_cats = t.elapsed();
    let t = std::time::Instant::now();
    let br = cl.breakdown(&idx);
    let t_br = t.elapsed();
    println!(
        "categoria de cada item: {:.0} ms; resumo: {:.1} ms; {} blocos",
        t_cats.as_secs_f64() * 1e3,
        t_br.as_secs_f64() * 1e3,
        br.blocks.len()
    );
    let total = idx.totals(ida_index::Index::ROOT).allocated;
    assert_eq!(br.bytes.iter().sum::<u64>(), total);
    for c in ida_classify::CATEGORIES {
        let b = br.bytes[c.index()];
        let n = br.blocks.iter().filter(|x| x.category == c).count();
        println!(
            "{:<16} {:>8.1} GB  {:>5.1}%  {:>4} blocos",
            c.key(),
            b as f64 / 1e9,
            b as f64 * 100.0 / total as f64,
            n
        );
    }
    let _ = cats;
    if std::env::var_os("IDA_MOSTRAR_NOMES").is_some() {
        for b in br.blocks.iter().take(25) {
            println!(
                "    {:<14} {:>8.1} GB  {}  {}",
                b.category.key(),
                b.bytes as f64 / 1e9,
                idx.path(b.node, '\\'),
                b.owner.as_deref().unwrap_or("")
            );
        }
    }
}

/// Alertas com referência na unidade do Windows (Fase 4, etapa 2):
/// `cargo test --release -p ida-core --test programas alertas -- --ignored --nocapture`.
#[test]
#[ignore = "medição nesta máquina"]
fn alertas_desta_maquina() {
    use ida_core::alerts::{self, DeclaredGame};
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let root = format!("{drive}\\");
    let o = scan(
        std::path::Path::new(&root),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .expect("análise");
    let idx = o.index;
    let (cl, ident) = ida_core::session::classify_index(&idx, std::path::Path::new(&root));
    let t = std::time::Instant::now();
    let cats = cl.categories(&idx);
    let jogos: Vec<DeclaredGame> = ident
        .games
        .iter()
        .filter_map(|g| {
            Some(DeclaredGame {
                name: &g.name,
                launcher: g.launcher.name(),
                node: ida_identify::claims::locate(&idx, &root, &g.location)?,
                declared: g.declared_size?,
            })
        })
        .collect();
    let pack = ida_rules::active();
    let regras = ida_rules::matches(&idx, &ident.context, &pack);
    let agora = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let grupos = [
        (
            "maior que o declarado",
            alerts::larger_than_declared(&idx, &jogos),
        ),
        ("acima do esperado", alerts::above_expected(&idx, &regras)),
        (
            "dados sem dono",
            alerts::unowned_program_data(&idx, &cats, &ident.context),
        ),
        (
            "arquivo antigo",
            alerts::old_large_files(&idx, &cats, agora),
        ),
    ];
    println!(
        "{} jogos com tamanho declarado nesta unidade, {} regras com faixa numérica; alertas em {:.0} ms",
        jogos.len(),
        regras.iter().filter(|(_, r)| r.expected_max().is_some()).count(),
        t.elapsed().as_secs_f64() * 1e3
    );
    for (nome, lista) in &grupos {
        println!("{nome:<24} {:>3}", lista.len());
        if std::env::var_os("IDA_MOSTRAR_NOMES").is_some() {
            for a in lista {
                println!(
                    "    {:>7.1} GB  ref {:>7}  {}  [{}] {}",
                    a.measured as f64 / 1e9,
                    a.reference
                        .map(|r| format!("{:.1}", r as f64 / 1e9))
                        .unwrap_or_default(),
                    a.path,
                    a.source,
                    a.days.map(|d| format!("{d} dias")).unwrap_or_default()
                );
            }
        }
    }
}

/// Duplicados na unidade do Windows (Fase 4, etapa 3), lendo de verdade:
/// `cargo test --release -p ida-core --test programas duplicados -- --ignored --nocapture`.
#[test]
#[ignore = "medição nesta máquina (lê conteúdo)"]
fn duplicados_desta_maquina() {
    use std::sync::atomic::{AtomicBool, Ordering};
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let root = format!("{drive}\\");
    let o = scan(
        std::path::Path::new(&root),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .expect("análise");
    let idx = o.index;
    let (cl, _) = ida_core::session::classify_index(&idx, std::path::Path::new(&root));
    let cats = cl.categories(&idx);
    let t = std::time::Instant::now();
    let cands = ida_core::dups::candidates(&idx, &cats);
    let n = cands.len();
    let bytes: u64 = cands.iter().map(|c| c.size).sum();
    println!(
        "{n} candidatas ({:.1} GB) em {:.0} ms",
        bytes as f64 / 1e9,
        t.elapsed().as_secs_f64() * 1e3
    );
    let p = ida_core::dups::Progress::default();
    let t = std::time::Instant::now();
    let r = ida_core::dups::find_on_disk(cands, &AtomicBool::new(false), &p).unwrap();
    let rec: u64 = r.groups.iter().map(|g| g.reclaimable()).sum();
    println!(
        "funil em {:.1} s; {:.2} GB lidos; {} grupos; {:.2} GB em cópias; {} ilegíveis",
        t.elapsed().as_secs_f64(),
        p.bytes_read.load(Ordering::Relaxed) as f64 / 1e9,
        r.groups.len(),
        rec as f64 / 1e9,
        r.unreadable
    );
    let mut por_cat = std::collections::BTreeMap::<&str, (usize, u64)>::new();
    for g in &r.groups {
        let e = por_cat.entry(cats[g.nodes[0] as usize].key()).or_default();
        e.0 += 1;
        e.1 += g.reclaimable();
    }
    for (c, (k, b)) in por_cat {
        println!("  {c:<16} {k:>4} grupos  {:.2} GB", b as f64 / 1e9);
    }
    if std::env::var_os("IDA_MOSTRAR_NOMES").is_some() {
        for g in r.groups.iter().take(15) {
            println!("    {:.2} GB × {}", g.size as f64 / 1e9, g.nodes.len());
            for &n in &g.nodes {
                println!("        {}", idx.path(n, '\\'));
            }
        }
    }
}

/// Simulação do plano (Fase 5, etapa 1) com os maiores blocos de cada
/// categoria da unidade do Windows, contra o disco de verdade (só leitura):
/// `cargo test --release -p ida-core --test programas simulacao -- --ignored --nocapture`.
#[test]
#[ignore = "medição nesta máquina"]
fn simulacao_desta_maquina() {
    let drive = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into());
    let root = format!("{drive}\\");
    let o = scan(
        std::path::Path::new(&root),
        Backend::WinApi,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .expect("análise");
    let idx = o.index;
    let (cl, _) = ida_core::session::classify_index(&idx, std::path::Path::new(&root));
    let br = cl.breakdown(&idx);
    let mut itens: Vec<u32> = Vec::new();
    // A pasta do perfil inteira (Seus arquivos) engoliria os outros itens.
    for c in ida_classify::CATEGORIES
        .into_iter()
        .filter(|&c| c != ida_classify::Category::UserData)
    {
        itens.extend(
            br.blocks
                .iter()
                .filter(|b| b.category == c)
                .take(5)
                .map(|b| b.node),
        );
    }
    // E os 10 maiores arquivos sem categoria ou do usuário.
    let cats = cl.categories(&idx);
    itens.extend(
        idx.largest_files(400)
            .into_iter()
            .filter(|&n| {
                matches!(
                    cats[n as usize],
                    ida_classify::Category::UserData | ida_classify::Category::Unknown
                )
            })
            .take(10),
    );
    let t = std::time::Instant::now();
    let r = ida_core::plano::simulate(&idx, &cl, &itens, &ida_core::vivo::Disco);
    println!(
        "{} itens simulados em {:.0} ms",
        r.len(),
        t.elapsed().as_secs_f64() * 1e3
    );
    let mut por_validador = std::collections::BTreeMap::<u8, usize>::new();
    for x in &r {
        for c in x.checks.iter().filter(|c| !c.ok) {
            *por_validador.entry(c.check as u8).or_default() += 1;
        }
    }
    println!(
        "passariam: {}; recusados: {}; recusas por validador: {:?}",
        r.iter().filter(|x| x.ok).count(),
        r.iter().filter(|x| !x.ok).count(),
        por_validador
    );
    if std::env::var_os("IDA_MOSTRAR_NOMES").is_some() {
        for x in &r {
            let falhas: Vec<String> = x
                .checks
                .iter()
                .filter(|c| !c.ok)
                .map(|c| format!("{}: {}", c.check as u8, c.note))
                .collect();
            println!(
                "  {} {}  {}",
                if x.ok { "ok" } else { "--" },
                x.path,
                falhas.join(" | ")
            );
        }
    }
}
