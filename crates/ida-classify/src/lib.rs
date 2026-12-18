//! Classificação (ADR 0013): junta as alegações sobre itens do índice e dá a
//! cada item uma categoria, um rótulo de segurança e o motivo.
//!
//! Função pura, sem E/S. As alegações ficam só nos nós a que se referem
//! ("âncoras"); cada item herda do ancestral mais próximo, então o custo não
//! depende do tamanho do índice. Regras de segurança:
//! - o que está dentro de um item protegido (proteção da subárvore) é protegido,
//!   e nada abaixo afrouxa isso;
//! - várias alegações no mesmo item: categoria e dono vêm da de maior
//!   precedência; a segurança é a mais restritiva entre elas;
//! - "Pode ser movido" só com evidência de confiança alta e nunca em itens com
//!   acesso negado, na nuvem ou com links;
//! - sem alegação, o item é Desconhecido. Não existe "seguro para remover".

use std::collections::HashMap;

use ida_index::{flags, Index, NodeId};

pub mod builtin;
mod summary;

pub use summary::{Block, Breakdown, CATEGORIES};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Category {
    System,
    Program,
    Game,
    SharedComponent,
    UserData,
    Cache,
    Development,
    Unknown,
}

impl Category {
    /// Nome estável (interface, arquivos).
    pub fn key(self) -> &'static str {
        match self {
            Category::System => "sistema",
            Category::Program => "programa",
            Category::Game => "jogo",
            Category::SharedComponent => "componente",
            Category::UserData => "usuario",
            Category::Cache => "cache",
            Category::Development => "desenvolvimento",
            Category::Unknown => "desconhecido",
        }
    }
}

/// Rótulo de segurança, do menos ao mais restritivo. Só orienta: nenhuma ação
/// existe antes da Fase 5.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Safety {
    Movable,
    Review,
    DoNotModify,
    Protected,
}

impl Safety {
    pub fn key(self) -> &'static str {
        match self {
            Safety::Movable => "pode-mover",
            Safety::Review => "revisar",
            Safety::DoNotModify => "nao-modificar",
            Safety::Protected => "protegido",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Confidence {
    Low,
    Medium,
    High,
}

/// Camada de origem, na ordem de precedência (a primeira vence).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// Proteções embutidas no binário.
    BuiltIn,
    /// Confirmação do usuário.
    User,
    /// Launchers e Registro.
    Provider,
    /// Pacote de regras assinado.
    Rule,
    /// Assinatura de motor, catálogo, Game Bar.
    Heuristic,
}

/// Até onde uma alegação vale.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    /// O item e tudo dentro dele.
    Subtree,
    /// Só o próprio item (ex.: a pasta Arquivos de Programas, não os programas).
    Node,
}

/// Uma prova, mostrada em "Por que essa classificação?".
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Evidence {
    pub layer: Layer,
    pub confidence: Confidence,
    /// Frase para o usuário ("Pasta do Windows").
    pub what: String,
    /// De onde veio, verificável (arquivo e campo, chave do Registro, regra).
    pub source: String,
}

/// O que uma fonte afirma sobre um item do índice.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Claim {
    pub node: NodeId,
    pub scope: Scope,
    pub category: Category,
    pub safety: Safety,
    /// Produto a que o item pertence ("Cyberpunk 2077 · Steam").
    pub owner: Option<String>,
    pub evidence: Evidence,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Anchor {
    category: Category,
    safety: Safety,
    owner: Option<String>,
    /// A vencedora primeiro, depois as outras, na ordem de precedência.
    evidence: Vec<Evidence>,
}

impl Anchor {
    fn from_claims(mut cs: Vec<Claim>) -> Anchor {
        cs.sort_by(|a, b| cmp_evidence(&a.evidence, &b.evidence));
        Anchor {
            category: cs[0].category,
            // A mais restritiva entre as alegações do mesmo item.
            safety: cs.iter().map(|c| c.safety).max().unwrap_or(Safety::Review),
            owner: cs.iter().find_map(|c| c.owner.clone()),
            evidence: {
                // A mesma prova vinda duas vezes aparece uma vez só.
                let mut ev: Vec<Evidence> = Vec::new();
                for c in cs {
                    if !ev.contains(&c.evidence) {
                        ev.push(c.evidence);
                    }
                }
                ev
            },
        }
    }
}

/// Resultado para um item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Verdict {
    pub category: Category,
    pub safety: Safety,
    pub owner: Option<String>,
    /// Motivos, do mais forte ao mais fraco.
    pub reasons: Vec<Evidence>,
    /// Item de onde a classificação foi herdada (`None`: do próprio item ou
    /// de nenhum).
    pub inherited_from: Option<NodeId>,
}

/// Classificação de um índice inteiro.
#[derive(Clone, Debug, Default)]
pub struct Classification {
    /// Alegações que valem para o item e tudo dentro dele.
    subtree: HashMap<NodeId, Anchor>,
    /// Alegações que valem só para o próprio item.
    node: HashMap<NodeId, Anchor>,
}

fn cmp_evidence(a: &Evidence, b: &Evidence) -> std::cmp::Ordering {
    a.layer.cmp(&b.layer).then(b.confidence.cmp(&a.confidence))
}

/// Junta as alegações. Alegações para nós inexistentes são ignoradas.
pub fn classify(idx: &Index, claims: Vec<Claim>) -> Classification {
    let mut sub: HashMap<NodeId, Vec<Claim>> = HashMap::new();
    let mut own: HashMap<NodeId, Vec<Claim>> = HashMap::new();
    for c in claims {
        if (c.node as usize) < idx.len() {
            match c.scope {
                Scope::Subtree => sub.entry(c.node).or_default().push(c),
                Scope::Node => own.entry(c.node).or_default().push(c),
            }
        }
    }
    Classification {
        subtree: sub
            .into_iter()
            .map(|(n, cs)| (n, Anchor::from_claims(cs)))
            .collect(),
        node: own
            .into_iter()
            .map(|(n, cs)| (n, Anchor::from_claims(cs)))
            .collect(),
    }
}

impl Classification {
    /// Quantos itens têm alegação própria.
    pub fn anchors(&self) -> usize {
        self.subtree.len() + self.node.len()
    }

    pub fn verdict(&self, idx: &Index, node: NodeId) -> Verdict {
        let unknown = || Verdict {
            category: Category::Unknown,
            safety: Safety::Review,
            owner: None,
            reasons: vec![Evidence {
                layer: Layer::Heuristic,
                confidence: Confidence::Low,
                what: "Nenhum provedor ou regra reconhece este item".into(),
                source: "sem evidência".into(),
            }],
            inherited_from: None,
        };
        if (node as usize) >= idx.len() {
            return unknown();
        }
        let f = idx.flags(node);
        if f & flags::FS_METADATA != 0 {
            return Verdict {
                category: Category::System,
                safety: Safety::Protected,
                owner: None,
                reasons: vec![Evidence {
                    layer: Layer::BuiltIn,
                    confidence: Confidence::High,
                    what: "Estrutura interna do sistema de arquivos".into(),
                    source: "proteção embutida: metadados do NTFS".into(),
                }],
                inherited_from: None,
            };
        }
        // Âncora de subárvore mais próxima e a proteção de subárvore mais alta
        // no caminho até a raiz.
        let mut nearest: Option<(NodeId, &Anchor)> = None;
        let mut guard: Option<&Anchor> = None;
        let mut cur = Some(node);
        let mut steps = 0usize;
        while let Some(c) = cur {
            if let Some(a) = self.subtree.get(&c) {
                if nearest.is_none() {
                    nearest = Some((c, a));
                }
                if a.safety == Safety::Protected {
                    guard = Some(a);
                }
            }
            cur = idx.parent(c);
            steps += 1;
            if steps > idx.len() {
                break; // defesa contra ciclo
            }
        }
        let own = self.node.get(&node);
        let mut v = match (own, nearest) {
            (None, None) => return unknown(),
            (Some(o), near) => {
                // A alegação do próprio item define categoria e dono; a de
                // subárvore no mesmo item ou acima só pode endurecer.
                let mut reasons = o.evidence.clone();
                let mut safety = o.safety;
                if let Some((_, a)) = near.filter(|(n, _)| *n == node) {
                    safety = safety.max(a.safety);
                    reasons.extend(a.evidence.iter().cloned());
                }
                Verdict {
                    category: o.category,
                    safety,
                    owner: o.owner.clone(),
                    reasons,
                    inherited_from: None,
                }
            }
            (None, Some((from, a))) => Verdict {
                category: a.category,
                safety: a.safety,
                owner: a.owner.clone(),
                reasons: a.evidence.clone(),
                inherited_from: (from != node).then_some(from),
            },
        };
        if let Some(g) = guard {
            if v.safety != Safety::Protected || !v.reasons.contains(&g.evidence[0]) {
                if !v.reasons.contains(&g.evidence[0]) {
                    let mut r = g.evidence[0].clone();
                    r.what = format!("Dentro de um item protegido: {}", r.what);
                    v.reasons.insert(0, r);
                }
                v.safety = Safety::Protected;
            }
        }
        if v.safety == Safety::Movable {
            let strong = v.reasons.first().map(|e| e.confidence) == Some(Confidence::High);
            let risky = f & (flags::ACCESS_DENIED | flags::CLOUD | flags::REPARSE) != 0;
            if !strong || risky {
                v.safety = Safety::Review;
            }
        }
        v
    }
}

#[cfg(test)]
mod tests;
