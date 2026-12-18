//! Alertas com referência (Fase 4, etapa 2; ADR 0014): cada alerta traz o
//! número medido e a referência com que foi comparado. Sem referência
//! confiável, não há alerta. Os textos ficam na interface (que formata os
//! tamanhos); aqui só os fatos.

use ida_classify::builtin::Context;
use ida_classify::Category;
use ida_index::{flags, Index, NodeId};
use ida_rules::Rule;
use ida_store::history::Point;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    /// Jogo ocupa bem mais do que o launcher declara.
    LargerThanDeclared,
    /// Pasta "grande, mas esperada" acima da faixa típica da regra.
    AboveExpected,
    /// A unidade cresceu muito mais rápido que o normal dela.
    FastGrowth,
    /// Pasta grande em dados de programas que nada reconhece.
    UnownedProgramData,
    /// Arquivo grande sem alteração há muito tempo.
    OldLargeFile,
}

impl Kind {
    pub fn key(self) -> &'static str {
        match self {
            Kind::LargerThanDeclared => "maior-que-declarado",
            Kind::AboveExpected => "acima-do-esperado",
            Kind::FastGrowth => "crescimento-rapido",
            Kind::UnownedProgramData => "dados-sem-dono",
            Kind::OldLargeFile => "arquivo-antigo",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Alert {
    pub kind: Kind,
    pub node: Option<NodeId>,
    pub path: String,
    /// O que foi medido (bytes).
    pub measured: u64,
    /// A referência (bytes), quando é um número.
    pub reference: Option<u64>,
    /// O que é ("Baldur's Gate 3", texto da regra...).
    pub label: String,
    /// De onde vem a referência ("Steam", "regra windows-winsxs", "histórico").
    pub source: String,
    /// Dias: idade do arquivo, ou o período do crescimento.
    pub days: Option<u64>,
}

const GB: u64 = 1_000_000_000;
const DAY: u64 = 86_400;

/// Um jogo de launcher com o tamanho que o launcher declara.
pub struct DeclaredGame<'a> {
    pub name: &'a str,
    pub launcher: &'a str,
    pub node: NodeId,
    pub declared: u64,
}

/// Jogos com mais de 25% **e** mais de 2 GB acima do declarado. Compara o
/// tamanho lógico (o que o launcher conta), não o alocado.
pub fn larger_than_declared(idx: &Index, games: &[DeclaredGame]) -> Vec<Alert> {
    games
        .iter()
        .filter(|g| (g.node as usize) < idx.len() && g.declared >= GB)
        .filter_map(|g| {
            let m = idx.totals(g.node).logical;
            (m >= g.declared + 2 * GB && m * 4 >= g.declared * 5).then(|| Alert {
                kind: Kind::LargerThanDeclared,
                node: Some(g.node),
                path: idx.path(g.node, '\\'),
                measured: m,
                reference: Some(g.declared),
                label: g.name.to_owned(),
                source: g.launcher.to_owned(),
                days: None,
            })
        })
        .collect()
}

/// Pastas reconhecidas por uma regra com faixa típica numérica, 25% ou mais
/// acima do limite de cima. A margem existe porque pastas do Windows dividem
/// arquivos por hard link (WinSxS e System32): o índice conta cada arquivo em
/// um só nome, e qual nome muda entre análises (medido: ±0,9 GB no WinSxS).
pub fn above_expected(idx: &Index, matches: &[(NodeId, &Rule)]) -> Vec<Alert> {
    matches
        .iter()
        .filter_map(|&(n, r)| {
            let max = r.expected_max()?;
            let m = idx.totals(n).allocated;
            (m >= max + max / 4).then(|| Alert {
                kind: Kind::AboveExpected,
                node: Some(n),
                path: idx.path(n, '\\'),
                measured: m,
                reference: Some(max),
                label: r.text.clone(),
                source: format!("regra {}", r.id),
                days: None,
            })
        })
        .collect()
}

/// Crescimento dos últimos 7 dias contra o ritmo semanal das semanas
/// anteriores (até 8). Precisa de histórico de pelo menos 3 semanas; alerta
/// com +10 GB e 3 vezes o ritmo normal (mínimo de 1 GB por semana).
pub fn fast_growth(points: &[Point], now: u64, root: &str) -> Option<Alert> {
    let mut p: Vec<&Point> = points.iter().filter(|p| p.unix <= now).collect();
    p.sort_by_key(|p| p.unix);
    let last = *p.last()?;
    if now.saturating_sub(last.unix) > 2 * DAY {
        return None; // a última medida não é de agora
    }
    // A medida mais recente com pelo menos 7 dias.
    let week_ago = p.iter().rev().find(|x| last.unix - x.unix >= 7 * DAY)?;
    let window = last.unix - week_ago.unix;
    if window > 10 * DAY {
        return None; // buraco no histórico: não é "a última semana"
    }
    // A medida mais antiga entre 2 e 8 semanas antes disso: o ritmo normal.
    let start = p.iter().find(|x| {
        x.unix <= week_ago.unix && (14 * DAY..=56 * DAY).contains(&(week_ago.unix - x.unix))
    })?;
    let weeks = (week_ago.unix - start.unix) as f64 / (7 * DAY) as f64;
    let normal = ((week_ago.used as f64 - start.used as f64) / weeks).max(GB as f64);
    let recent = last.used as i128 - week_ago.used as i128;
    (recent >= (10 * GB) as i128 && recent as f64 >= 3.0 * normal).then(|| Alert {
        kind: Kind::FastGrowth,
        node: Some(Index::ROOT),
        path: root.to_owned(),
        measured: recent as u64,
        reference: Some(normal as u64),
        label: String::new(),
        source: "histórico da unidade".into(),
        days: Some(window / DAY),
    })
}

/// Pastas de 1 GB ou mais em `ProgramData` e em `AppData` do usuário atual
/// que nenhum provedor, regra ou confirmação reconhece. Não afirma que são
/// restos de programa: só que nada as reconhece.
pub fn unowned_program_data(idx: &Index, cats: &[Category], ctx: &Context) -> Vec<Alert> {
    if !(ctx.volume_root && ctx.system_volume) || cats.len() != idx.len() {
        return Vec::new();
    }
    let mut bases: Vec<Vec<&str>> = vec![vec!["ProgramData"]];
    if let Some(u) = ctx.current_user.as_deref() {
        for d in ["Local", "Roaming", "LocalLow"] {
            bases.push(vec!["Users", u, "AppData", d]);
        }
    }
    let mut out = Vec::new();
    for b in bases {
        let Some(base) = idx.lookup(b.iter().copied()) else {
            continue;
        };
        for c in idx.children(base) {
            let m = idx.totals(c).allocated;
            if idx.is_dir(c) && m >= GB && cats[c as usize] == Category::Unknown {
                out.push(Alert {
                    kind: Kind::UnownedProgramData,
                    node: Some(c),
                    path: idx.path(c, '\\'),
                    measured: m,
                    reference: None,
                    label: idx.name(c).to_owned(),
                    source: "nenhum programa, jogo ou regra reconhece".into(),
                    days: None,
                });
            }
        }
    }
    out
}

/// FILETIME (100 ns desde 1601) → segundos Unix.
fn unix_of(filetime: u64) -> Option<u64> {
    (filetime / 10_000_000).checked_sub(11_644_473_600)
}

/// Até 20 arquivos de 1 GB ou mais, dos seus arquivos ou sem categoria, sem
/// alteração há mais de 2 anos (a data de último acesso não é usada: o
/// Windows não a mantém por padrão).
pub fn old_large_files(idx: &Index, cats: &[Category], now: u64) -> Vec<Alert> {
    if cats.len() != idx.len() {
        return Vec::new();
    }
    let mut out: Vec<Alert> = (0..idx.len() as NodeId)
        .filter(|&n| {
            let f = idx.flags(n);
            f & (flags::DIR | flags::HARDLINK_DUP | flags::FS_METADATA) == 0
                && matches!(cats[n as usize], Category::UserData | Category::Unknown)
                && idx.own_size(n).1 >= GB
        })
        .filter_map(|n| {
            let t = unix_of(idx.modified(n))?;
            let age = now.checked_sub(t)? / DAY;
            (age >= 730).then(|| Alert {
                kind: Kind::OldLargeFile,
                node: Some(n),
                path: idx.path(n, '\\'),
                measured: idx.own_size(n).1,
                reference: None,
                label: idx.name(n).to_owned(),
                source: "data de modificação".into(),
                days: Some(age),
            })
        })
        .collect();
    out.sort_by_key(|a| std::cmp::Reverse(a.measured));
    out.truncate(20);
    out
}
