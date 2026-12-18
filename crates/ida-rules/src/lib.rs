//! Pacotes de regras (ADR 0005 e 0013): formato TOML declarativo, validado na
//! leitura. O pacote embutido vai dentro do executável; os baixados pela
//! internet (Releases do GitHub) têm assinatura Ed25519 verificada no
//! download e a cada carregamento ([`sign`]).
//!
//! Um pacote pode acrescentar proteções e explicações, **nunca afrouxar**:
//! "pode ser movido" é recusado na leitura, e as proteções embutidas
//! continuam valendo por cima de qualquer regra (`ida-classify`).
//!
//! ```toml
//! formato = 1
//! versao = 1               # só cresce; um pacote antigo nunca substitui um novo
//! nome = "regras embutidas"
//! data = "2026-12-13"
//!
//! [[regra]]
//! id = "dev-node-modules"
//! onde = "nome"            # sistema | unidade | perfil | nome
//! nome = "node_modules"    # para onde = "nome"; senão: caminho = 'Windows\WinSxS'
//! irmao = "package.json"   # opcional: arquivo que precisa existir ao lado
//! fora_de = ["AppData"]    # opcional: não vale abaixo de pastas com estes nomes
//! categoria = "desenvolvimento"
//! seguranca = "revisar"
//! texto = "Dependências de um projeto JavaScript"
//! recriavel = true         # opcional
//! esperado = "5 a 15 GB"   # opcional: "grande, mas esperado"
//! ```

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock, RwLock};

pub mod release;
pub mod sign;

use ida_classify::builtin::Context;
use ida_classify::{Category, Claim, Confidence, Evidence, Layer, Safety, Scope};
use ida_index::{Index, NodeId};

/// Versão do formato que este código entende.
pub const FORMAT: i64 = 1;
/// Maior pacote aceito (texto).
pub const MAX_BYTES: usize = 1024 * 1024;
pub const MAX_RULES: usize = 5_000;
const MAX_TEXT: usize = 300;

/// Onde a regra procura.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Where {
    /// Caminho a partir da raiz da unidade do Windows.
    System,
    /// Caminho a partir da raiz de qualquer unidade.
    Volume,
    /// Caminho dentro da pasta do perfil do usuário atual.
    Profile,
    /// Qualquer pasta com este nome, em qualquer lugar.
    Name,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub place: Where,
    /// Partes do caminho (para sistema, unidade e perfil).
    pub path: Vec<String>,
    /// Nome da pasta (para `Name`).
    pub name: String,
    /// Arquivo que precisa existir ao lado da pasta (mesma pasta-mãe).
    pub sibling: Option<String>,
    /// Arquivo ou pasta que precisa existir dentro da pasta.
    pub contains: Option<String>,
    /// Nomes de pasta acima dos quais a regra não vale (ex.: `node_modules`
    /// dentro de um programa instalado não é de um projeto).
    pub outside: Vec<String>,
    pub category: Category,
    pub safety: Safety,
    pub text: String,
    /// "Grande, mas esperado": faixa típica de tamanho, em texto.
    pub expected: Option<String>,
    /// O programa baixa ou gera de novo se faltar.
    pub recreatable: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pack {
    /// Número da versão: só cresce de uma publicação para a outra.
    pub version: u32,
    pub name: String,
    pub date: String,
    pub rules: Vec<Rule>,
}

fn category(s: &str) -> Option<Category> {
    Some(match s {
        "sistema" => Category::System,
        "programa" => Category::Program,
        "jogo" => Category::Game,
        "componente" => Category::SharedComponent,
        "usuario" => Category::UserData,
        "cache" => Category::Cache,
        "desenvolvimento" => Category::Development,
        _ => return None,
    })
}

fn safety(s: &str) -> Option<Safety> {
    // "pode-mover" fica de fora de propósito: pacote nenhum afrouxa.
    Some(match s {
        "revisar" => Safety::Review,
        "nao-modificar" => Safety::DoNotModify,
        "protegido" => Safety::Protected,
        _ => return None,
    })
}

/// Nome de pasta ou arquivo aceito numa regra.
fn plain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 255
        && s != "."
        && s != ".."
        && !s.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|'])
        && !s.chars().any(char::is_control)
}

/// Lê e valida um pacote. Qualquer problema recusa o pacote inteiro.
pub fn parse(text: &str) -> Result<Pack, String> {
    if text.len() > MAX_BYTES {
        return Err("pacote grande demais".into());
    }
    let t: toml::Table = text.parse().map_err(|e| format!("TOML inválido: {e}"))?;
    let s = |tb: &toml::Table, k: &str| tb.get(k).and_then(|v| v.as_str()).map(str::to_owned);
    if t.get("formato").and_then(|v| v.as_integer()) != Some(FORMAT) {
        return Err(format!(
            "formato desconhecido (este app entende o {FORMAT})"
        ));
    }
    let version = t
        .get("versao")
        .and_then(|v| v.as_integer())
        .and_then(|v| u32::try_from(v).ok())
        .filter(|&v| v > 0)
        .ok_or("pacote sem `versao` (inteiro positivo)")?;
    let name = s(&t, "nome").ok_or("pacote sem nome")?;
    let date = s(&t, "data").ok_or("pacote sem data")?;
    if name.chars().count() > 80 || date.chars().count() > 20 {
        return Err("nome ou data longos demais".into());
    }
    let list = match t.get("regra") {
        None => {
            return Ok(Pack {
                version,
                name,
                date,
                rules: Vec::new(),
            })
        }
        Some(v) => v
            .as_array()
            .ok_or("`regra` precisa ser uma lista de tabelas")?,
    };
    if list.len() > MAX_RULES {
        return Err("regras demais".into());
    }
    let mut rules = Vec::new();
    let mut ids = HashSet::new();
    for (i, v) in list.iter().enumerate() {
        let r = v.as_table().ok_or(format!("regra {i}: não é uma tabela"))?;
        let field = |k: &str| s(r, k).ok_or(format!("regra {i}: falta `{k}`"));
        let id = field("id")?;
        if !plain(&id) || !ids.insert(id.clone()) {
            return Err(format!("regra {i}: id inválido ou repetido"));
        }
        let place = match field("onde")?.as_str() {
            "sistema" => Where::System,
            "unidade" => Where::Volume,
            "perfil" => Where::Profile,
            "nome" => Where::Name,
            o => return Err(format!("regra {id}: `onde` desconhecido ({o})")),
        };
        let (path, name) = if place == Where::Name {
            let n = field("nome")?;
            if !plain(&n) {
                return Err(format!("regra {id}: nome inválido"));
            }
            (Vec::new(), n)
        } else {
            let c = field("caminho")?;
            let parts: Vec<String> = c.split('\\').map(str::to_owned).collect();
            if parts.iter().any(|p| !plain(p)) || parts.len() > 32 {
                return Err(format!("regra {id}: caminho inválido"));
            }
            (parts, String::new())
        };
        let opt_plain = |k: &str| -> Result<Option<String>, String> {
            match s(r, k) {
                Some(v) if plain(&v) => Ok(Some(v)),
                Some(_) => Err(format!("regra {id}: `{k}` inválido")),
                None => Ok(None),
            }
        };
        let outside: Vec<String> = match r.get("fora_de") {
            None => Vec::new(),
            Some(v) => v
                .as_array()
                .ok_or(format!("regra {id}: `fora_de` precisa ser uma lista"))?
                .iter()
                .map(|x| x.as_str().filter(|x| plain(x)).map(str::to_owned))
                .collect::<Option<Vec<_>>>()
                .filter(|v| v.len() <= 32)
                .ok_or(format!("regra {id}: `fora_de` inválido"))?,
        };
        let text = field("texto")?;
        let expected = s(r, "esperado");
        if text.is_empty()
            || text.chars().count() > MAX_TEXT
            || expected.as_ref().is_some_and(|e| e.chars().count() > 60)
        {
            return Err(format!("regra {id}: texto vazio ou longo demais"));
        }
        rules.push(Rule {
            sibling: opt_plain("irmao")?,
            contains: opt_plain("contem")?,
            outside,
            category: category(&field("categoria")?)
                .ok_or(format!("regra {id}: categoria desconhecida"))?,
            safety: safety(&field("seguranca")?).ok_or(format!(
                "regra {id}: segurança desconhecida (pode-mover não é aceito)"
            ))?,
            recreatable: r
                .get("recriavel")
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            text,
            expected,
            id,
            place,
            path,
            name,
        });
    }
    Ok(Pack {
        version,
        name,
        date,
        rules,
    })
}

/// O pacote que vai dentro do executável.
pub fn embedded() -> Arc<Pack> {
    static PACK: OnceLock<Arc<Pack>> = OnceLock::new();
    PACK.get_or_init(|| {
        // Testado no CI; se um dia falhar, o app segue sem as regras.
        Arc::new(
            parse(include_str!("../regras/embutidas.toml")).unwrap_or(Pack {
                version: 0,
                name: "vazio".into(),
                date: String::new(),
                rules: Vec::new(),
            }),
        )
    })
    .clone()
}

static ACTIVE: RwLock<Option<Arc<Pack>>> = RwLock::new(None);

/// O pacote em uso: o embutido, até o app escolher um baixado e já
/// verificado com [`set_active`].
pub fn active() -> Arc<Pack> {
    match ACTIVE.read() {
        Ok(a) => a.clone().unwrap_or_else(embedded),
        Err(_) => embedded(),
    }
}

/// Troca o pacote em uso (vale para as próximas classificações).
pub fn set_active(pack: Arc<Pack>) {
    if let Ok(mut a) = ACTIVE.write() {
        *a = Some(pack);
    }
}

fn has_child(idx: &Index, n: NodeId, name: &str) -> bool {
    idx.children(n)
        .any(|c| idx.name(c).eq_ignore_ascii_case(name))
}

fn claim(pack: &Pack, r: &Rule, node: NodeId) -> Claim {
    let mut what = r.text.clone();
    if let Some(e) = &r.expected {
        what.push_str(&format!(". Grande, mas esperado (típico: {e})"));
    }
    if r.recreatable {
        what.push_str(". Recriável: o programa baixa ou gera de novo se faltar");
    }
    Claim {
        node,
        scope: Scope::Subtree,
        category: r.category,
        safety: r.safety,
        owner: None,
        evidence: Evidence {
            layer: Layer::Rule,
            confidence: Confidence::Medium,
            what,
            source: format!(
                "regra {} do pacote \"{}\", versão {} ({})",
                r.id, pack.name, pack.version, pack.date
            ),
        },
    }
}

impl Rule {
    /// Limite de cima da faixa "grande, mas esperado", quando ela é um
    /// intervalo simples ("5 a 15 GB", "200 a 800 MB"). Faixas descritas de
    /// outro jeito ("até alguns GB", "2 a 10 GB por emulador") não viram
    /// número: sem referência exata, não há alerta.
    pub fn expected_max(&self) -> Option<u64> {
        let e = self.expected.as_deref()?.trim();
        let (range, unit) = e.rsplit_once(' ')?;
        let mult: u64 = match unit {
            "GB" => 1_000_000_000,
            "MB" => 1_000_000,
            _ => return None,
        };
        let (lo, hi) = range.split_once(" a ")?;
        let num = |t: &str| {
            t.trim()
                .replace(',', ".")
                .parse::<f64>()
                .ok()
                .filter(|v| v.is_finite() && *v >= 0.0)
        };
        let (lo, hi) = (num(lo)?, num(hi)?);
        (lo <= hi).then_some((hi * mult as f64) as u64)
    }
}

/// Alegações das regras de `pack` para o índice.
pub fn claims(idx: &Index, ctx: &Context, pack: &Pack) -> Vec<Claim> {
    matches(idx, ctx, pack)
        .into_iter()
        .map(|(n, r)| claim(pack, r, n))
        .collect()
}

/// Onde cada regra de `pack` vale no índice.
pub fn matches<'p>(idx: &Index, ctx: &Context, pack: &'p Pack) -> Vec<(NodeId, &'p Rule)> {
    let mut out = Vec::new();
    let outside_ok = |r: &Rule, n: NodeId| {
        let mut cur = idx.parent(n);
        while let Some(p) = cur {
            let name = idx.name(p);
            if r.outside.iter().any(|o| o.eq_ignore_ascii_case(name)) {
                return false;
            }
            cur = idx.parent(p);
        }
        true
    };
    let ok = |r: &Rule, n: NodeId| {
        outside_ok(r, n)
            && r.contains.as_deref().map_or(true, |c| has_child(idx, n, c))
            && r.sibling.as_deref().map_or(true, |s| {
                idx.parent(n).is_some_and(|p| has_child(idx, p, s))
            })
    };
    // Regras de caminho.
    for r in pack.rules.iter().filter(|r| r.place != Where::Name) {
        let base: Vec<String> = match r.place {
            Where::System if ctx.volume_root && ctx.system_volume => Vec::new(),
            Where::Volume if ctx.volume_root => Vec::new(),
            Where::Profile if ctx.volume_root && ctx.system_volume => match &ctx.current_user {
                Some(u) => vec!["Users".into(), u.clone()],
                None => continue,
            },
            _ => continue,
        };
        let parts = base.iter().chain(&r.path).map(String::as_str);
        if let Some(n) = idx.lookup(parts) {
            if ok(r, n) {
                out.push((n, r));
            }
        }
    }
    // Regras de nome: uma passada pelas pastas; a de cima vale (node_modules
    // dentro de node_modules conta uma vez).
    let by_name: HashMap<String, Vec<&'p Rule>> = pack
        .rules
        .iter()
        .filter(|r| r.place == Where::Name)
        .fold(HashMap::new(), |mut m, r| {
            m.entry(r.name.to_lowercase()).or_default().push(r);
            m
        });
    if by_name.is_empty() {
        return out;
    }
    let mut hits: Vec<(NodeId, &'p Rule)> = Vec::new();
    for n in (0..idx.len() as NodeId).filter(|&n| idx.is_dir(n)) {
        let Some(rs) = by_name.get(&idx.name(n).to_lowercase()) else {
            continue;
        };
        if let Some(r) = rs.iter().find(|r| ok(r, n)) {
            hits.push((n, r));
        }
    }
    let marked: HashSet<NodeId> = hits.iter().map(|h| h.0).collect();
    for (n, r) in hits {
        let mut cur = idx.parent(n);
        let mut nested = false;
        while let Some(p) = cur {
            if marked.contains(&p) {
                nested = true;
                break;
            }
            cur = idx.parent(p);
        }
        if !nested {
            out.push((n, r));
        }
    }
    out
}

#[cfg(test)]
mod tests;
