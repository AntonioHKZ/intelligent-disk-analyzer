//! Plano de operações em **simulação** (Fase 5, etapa 1; ADR 0015, proposto).
//! Só lê: monta o plano, roda os validadores que não precisam de acesso de
//! escrita e diz o espaço que de fato voltaria. Nenhuma operação existe aqui.
//!
//! O estado atual do disco vem de [`Probe`] (o de verdade é `crate::vivo`),
//! para os validadores serem testados sem disco.

use ida_classify::{Classification, Safety};
use ida_index::{flags, Index, NodeId};

/// O que o Windows diz agora sobre um item.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Live {
    pub dir: bool,
    /// Tamanho lógico (arquivos).
    pub size: u64,
    /// Última modificação (FILETIME).
    pub modified: u64,
    /// Atributos do Windows (`FILE_ATTRIBUTE_*`).
    pub attrs: u32,
    /// Quantos nomes o arquivo tem (hard links).
    pub links: u32,
    /// Identificador do arquivo no volume (número de série e índice): o
    /// executor exige o mesmo na hora de agir.
    pub file_id: u128,
    /// Caminho final que o Windows abriu (sem o prefixo `\\?\`).
    pub final_path: String,
    /// O caminho pedido com os nomes longos (o Windows aceita nomes curtos
    /// 8.3, como `RUNNER~1`); vazio se não foi possível expandir. Não segue
    /// junções: uma pasta trocada por junção continua diferente do caminho final.
    pub long_path: String,
    /// Uma pasta do caminho que é junção ou link simbólico, se houver.
    pub detour: Option<String>,
}

/// Lixeira de uma unidade.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bin {
    /// "Não mover para a Lixeira; remover imediatamente": tudo seria apagado de vez.
    pub nuke: bool,
    /// Capacidade máxima (bytes), quando o usuário configurou uma.
    pub max_bytes: Option<u64>,
}

pub trait Probe {
    fn live(&self, path: &str) -> Result<Live, String>;
    fn bin(&self, drive: char) -> Bin;
}

pub const ATTR_REPARSE: u32 = 0x400;
pub const ATTR_OFFLINE: u32 = 0x1000;
pub const ATTR_RECALL_ON_OPEN: u32 = 0x4_0000;
pub const ATTR_RECALL_ON_DATA_ACCESS: u32 = 0x40_0000;
const ATTR_CLOUD: u32 = ATTR_OFFLINE | ATTR_RECALL_ON_OPEN | ATTR_RECALL_ON_DATA_ACCESS;

/// Os validadores do ADR 0015 (o 5, "em uso", só existe na execução).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Check {
    SameItem = 1,
    NoDetour = 2,
    NotProtected = 3,
    NotCloud = 4,
    BinFits = 6,
    InsidePlan = 7,
    HonestGain = 8,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CheckResult {
    pub check: Check,
    pub ok: bool,
    /// Por quê (sempre preenchido quando falha).
    pub note: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemResult {
    pub node: NodeId,
    pub path: String,
    pub dir: bool,
    /// Todos os validadores passaram.
    pub ok: bool,
    /// Espaço que voltaria (0 se recusado).
    pub gain: u64,
    pub checks: Vec<CheckResult>,
}

fn pass(check: Check) -> CheckResult {
    CheckResult {
        check,
        ok: true,
        note: String::new(),
    }
}

fn fail(check: Check, note: impl Into<String>) -> CheckResult {
    CheckResult {
        check,
        ok: false,
        note: note.into(),
    }
}

/// `a` está dentro de `b` (ou é `b`)?
fn within(idx: &Index, a: NodeId, b: NodeId) -> bool {
    let mut cur = Some(a);
    let mut steps = 0;
    while let Some(c) = cur {
        if c == b {
            return true;
        }
        cur = idx.parent(c);
        steps += 1;
        if steps > idx.len() {
            break;
        }
    }
    false
}

/// Algum item da subárvore com a marca `f`? (Para de procurar no primeiro.)
fn any_inside(idx: &Index, n: NodeId, f: u16) -> Option<NodeId> {
    let mut stack = vec![n];
    while let Some(c) = stack.pop() {
        if idx.flags(c) & f != 0 {
            return Some(c);
        }
        stack.extend(idx.children(c));
    }
    None
}

/// Mesmo caminho, sem diferença de maiúsculas nem do prefixo `\\?\`.
fn same_path(a: &str, b: &str) -> bool {
    let n = |s: &str| {
        s.trim_start_matches(r"\\?\")
            .trim_end_matches('\\')
            .to_lowercase()
    };
    n(a) == n(b)
}

/// Simula o plano `items` (nós do índice atual) contra o estado do disco.
pub fn simulate(
    idx: &Index,
    cl: &Classification,
    items: &[NodeId],
    probe: &dyn Probe,
) -> Vec<ItemResult> {
    let mut out = Vec::new();
    for &n in items {
        if (n as usize) >= idx.len() || n == Index::ROOT {
            continue;
        }
        let path = idx.path(n, '\\');
        let dir = idx.is_dir(n);
        let mut checks = Vec::new();
        let live = probe.live(&path);

        // 7. Dentro do que foi aprovado: nada em dobro.
        match items.iter().find(|&&o| o != n && within(idx, n, o)) {
            Some(&o) => checks.push(fail(
                Check::InsidePlan,
                format!(
                    "já entra junto com {}, que também está no plano",
                    idx.path(o, '\\')
                ),
            )),
            None => checks.push(pass(Check::InsidePlan)),
        }

        // 1. Mesmo item que a análise viu.
        let same = match &live {
            Err(e) => Err(format!("não foi encontrado agora ({e})")),
            Ok(l) if l.dir != dir => Err("mudou de tipo (pasta ↔ arquivo) desde a análise".into()),
            Ok(l) if !dir && (l.size != idx.own_size(n).0 || l.modified != idx.modified(n)) => Err(
                "foi alterado desde a análise (tamanho ou data diferentes): analise de novo".into(),
            ),
            Ok(_) => Ok(()),
        };
        checks.push(match same {
            Ok(()) => pass(Check::SameItem),
            Err(e) => fail(Check::SameItem, e),
        });

        // 2. Caminho sem desvio (junções, links simbólicos).
        checks.push(match &live {
            Ok(l) if l.detour.is_some() => fail(
                Check::NoDetour,
                format!(
                    "o caminho passa por uma junção ou link: {}",
                    l.detour.as_deref().unwrap_or("")
                ),
            ),
            Ok(l) if l.attrs & ATTR_REPARSE != 0 || idx.flags(n) & flags::REPARSE != 0 => {
                fail(Check::NoDetour, "o próprio item é uma junção ou link")
            }
            Ok(l)
                if !same_path(&l.final_path, &path)
                    && (l.long_path.is_empty() || !same_path(&l.final_path, &l.long_path)) =>
            {
                fail(
                    Check::NoDetour,
                    format!("o Windows abriu outro lugar: {}", l.final_path),
                )
            }
            Ok(_) => pass(Check::NoDetour),
            Err(_) => fail(Check::NoDetour, "não foi possível conferir o caminho"),
        });

        // 3. Não protegido, nem ele nem nada dentro dele.
        let v = cl.verdict(idx, n);
        checks.push(if v.safety >= Safety::DoNotModify {
            fail(
                Check::NotProtected,
                format!(
                    "{}: {}",
                    if v.safety == Safety::Protected {
                        "protegido"
                    } else {
                        "não recomendado modificar"
                    },
                    v.reasons.first().map_or("", |r| r.what.as_str())
                ),
            )
        } else if let Some((inner, s, what)) = dir.then(|| cl.strictest_within(idx, n)).flatten() {
            fail(
                Check::NotProtected,
                format!(
                    "contém um item {}: {} ({what})",
                    if s == Safety::Protected {
                        "protegido"
                    } else {
                        "que não deve ser modificado"
                    },
                    idx.path(inner, '\\')
                ),
            )
        } else {
            pass(Check::NotProtected)
        });

        // 4. Não está na nuvem (apagar um placeholder apaga a cópia da nuvem).
        let cloud_live = live.as_ref().is_ok_and(|l| l.attrs & ATTR_CLOUD != 0);
        checks.push(match (cloud_live, any_inside(idx, n, flags::CLOUD)) {
            (true, _) => fail(
                Check::NotCloud,
                "é um arquivo da nuvem (OneDrive ou similar)",
            ),
            (_, Some(c)) => fail(
                Check::NotCloud,
                format!("contém arquivos da nuvem, como {}", idx.path(c, '\\')),
            ),
            _ => pass(Check::NotCloud),
        });

        // 8. Ganho honesto.
        let links = live.as_ref().map_or(1, |l| l.links.max(1));
        let (gain, note) = if !dir && links > 1 {
            (
                0,
                format!(
                    "o arquivo tem {links} nomes (hard links): o espaço só volta quando todos saem"
                ),
            )
        } else {
            (idx.totals(n).allocated, String::new())
        };
        checks.push(CheckResult {
            check: Check::HonestGain,
            ok: true,
            note,
        });

        // 6. A Lixeira da unidade comporta (senão o Windows apagaria de vez).
        let drive = path.chars().next().filter(|c| c.is_ascii_alphabetic());
        let size = idx.totals(n).logical;
        checks.push(match drive.map(|d| probe.bin(d.to_ascii_uppercase())) {
            None => fail(Check::BinFits, "unidade desconhecida"),
            Some(b) if b.nuke => fail(
                Check::BinFits,
                "a Lixeira desta unidade está configurada para remover na hora: nada seria recuperável",
            ),
            Some(Bin { max_bytes: Some(m), .. }) if size > m => fail(
                Check::BinFits,
                "maior que a capacidade da Lixeira desta unidade: o Windows apagaria de vez",
            ),
            Some(_) => pass(Check::BinFits),
        });

        checks.sort_by_key(|c| c.check);
        let ok = checks.iter().all(|c| c.ok);
        out.push(ItemResult {
            node: n,
            path,
            dir,
            ok,
            gain: if ok { gain } else { 0 },
            checks,
        });
    }
    out
}
