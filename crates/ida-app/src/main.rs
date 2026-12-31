//! Intelligent Disk Analyzer: núcleo (ADR 0002) e janela (Tauri 2, ADR 0012).
//!
//! A interface só chama os comandos abaixo, uma lista fechada; toda entrada
//! vinda dela é validada (letra de unidade, número de nó, ordem).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use ida_core::atualizacao;
use ida_core::regras::{self as pacotes, Origin, Settings};
use ida_core::session::{self, FastAvailability, Method, Phase, Session, StartError};
use ida_core::view::{self, Order};
use ida_store::history::{self, Point};
use ida_store::notes::{self, Note};
use ida_store::DataDir;
use serde::Serialize;
use tauri::{Manager, State, WebviewUrl, WebviewWindowBuilder};

struct Estado(Mutex<Session>);

/// Pasta de dados, a última análise já gravada no histórico e as anotações
/// do usuário ligadas aos nós do índice atual.
struct Dados {
    pasta: DataDir,
    registrada: Mutex<u64>,
    notas: Mutex<Notas>,
    regras: Mutex<Regras>,
    /// Análise registrada mais recente: (run, segundos Unix do fim).
    concluida_em: Mutex<(u64, u64)>,
    /// Última comparação calculada: (run, resultado).
    mudancas: Mutex<Option<(u64, Option<Mudancas>)>>,
    duplicados: Mutex<Duplicados>,
    /// Último download terminado (relatório): (sequência, deu certo, nome do arquivo).
    download: Mutex<(u64, bool, String)>,
    /// Plano de operações em simulação (ADR 0015): (análise, itens).
    plano: Mutex<(u64, Vec<u32>)>,
    /// Última simulação: o que o executor vai exigir de cada item aprovado.
    simulado: Mutex<Option<Simulado>>,
    /// Limpeza do repositório de componentes (DISM) em andamento ou concluída.
    componentes: Mutex<Componentes>,
    /// Cópia verificada (Fase 6).
    copia: Mutex<Copia>,
}

#[derive(Clone, Default, Serialize)]
struct Componentes {
    /// "parado", "limpando", "pronto" ou "falhou".
    fase: &'static str,
    /// Espaço livre ganho na unidade do Windows (medido antes e depois).
    liberado: Option<u64>,
    reiniciar: bool,
    erro: Option<String>,
    elevado: bool,
}

/// Itens aprovados na última simulação, com a identidade vista no disco.
struct Simulado {
    run: u64,
    quando: std::time::Instant,
    /// Itens do plano no momento da simulação (para conferir que não mudou).
    plano: Vec<u32>,
    /// (nó, caminho, o que o executor exige)
    aprovados: Vec<(u32, String, ida_exec::Expect)>,
}

/// Busca de duplicados em andamento ou concluída (ADR 0014).
#[derive(Default)]
struct Duplicados {
    /// Análise a que os nós do resultado se referem.
    run: u64,
    fase: &'static str,
    candidatos: usize,
    progresso: Arc<ida_core::dups::Progress>,
    cancelar: Arc<std::sync::atomic::AtomicBool>,
    resultado: Option<ida_core::dups::Outcome>,
    erro: Option<String>,
}

/// Ajustes da atualização das regras e se uma busca está em andamento.
struct Regras {
    ajustes: Settings,
    procurando: bool,
}

#[derive(Default)]
struct Notas {
    /// Análise a que `por_no` se refere (0: nenhuma).
    run: u64,
    raiz: String,
    por_no: HashMap<u32, Note>,
}

/// Lock na ordem sessão → notas, sempre.
fn notas_atuais<'a>(
    s: &Session,
    dados: &'a Dados,
) -> Result<std::sync::MutexGuard<'a, Notas>, String> {
    let mut n = dados.notas.lock().map_err(|_| "estado indisponível")?;
    let p = s.progress();
    if p.phase != Phase::Done {
        *n = Notas::default();
    } else if n.run != p.run {
        let raiz = p.root.unwrap_or_default();
        let lista = notes::load(&dados.pasta, &raiz).unwrap_or_default();
        let por_no = s
            .with_index(|idx| {
                lista
                    .into_iter()
                    .filter_map(|nt| view::resolve(idx, &nt.path).map(|id| (id, nt)))
                    .collect()
            })
            .unwrap_or_default();
        *n = Notas {
            run: p.run,
            raiz,
            por_no,
        };
        aplicar_marcas(s, &n);
    }
    Ok(n)
}

/// Reclassifica com as confirmações "é jogo" / "não é" das anotações.
fn aplicar_marcas(s: &Session, n: &Notas) {
    let marcas: Vec<(u32, bool)> = n
        .por_no
        .iter()
        .filter_map(|(id, nt)| nt.game.map(|g| (*id, g)))
        .collect();
    s.apply_user_marks(&marcas);
}

fn marcar(item: &mut Item, n: &Notas) {
    if let Some(nt) = n.por_no.get(&item.id) {
        item.ignorado = nt.ignored;
        item.nota = nt.text.clone();
        item.jogo_marcado = nt.game;
    }
}

#[derive(Serialize)]
struct Ponto {
    unix: u64,
    usado: u64,
    total: u64,
    entradas: u64,
}

#[derive(Serialize)]
struct Unidade {
    letra: String,
    rotulo: String,
    sistema: String,
    total: u64,
    livre: u64,
    midia: &'static str,
    removivel: bool,
}

#[derive(Serialize)]
struct Progresso {
    fase: &'static str,
    /// Como a análise concluída foi feita (`win-api`, `mft`, `mft-broker`).
    metodo: &'static str,
    erro: Option<String>,
    raiz: Option<String>,
    entradas: u64,
    bytes: u64,
    segundos: f64,
    /// Quando o índice aberto foi salvo (segundos Unix), se veio de snapshot.
    salva_em: Option<u64>,
}

#[derive(Serialize)]
struct Item {
    id: u32,
    nome: String,
    pasta: bool,
    alocado: u64,
    logico: u64,
    arquivos: u32,
    atributos: u16,
    tem_filhos: bool,
    /// Anotações do usuário (★ exclusões e notas).
    ignorado: bool,
    nota: String,
    /// Confirmação do usuário: é jogo, não é, ou nenhuma.
    jogo_marcado: Option<bool>,
    /// Classificação (ADR 0013): chaves estáveis de categoria e segurança.
    categoria: &'static str,
    seguranca: &'static str,
    dono: Option<String>,
    /// A classificação é do próprio item (não herdada de uma pasta acima).
    classe_propria: bool,
}

impl From<view::Item> for Item {
    fn from(i: view::Item) -> Self {
        Item {
            id: i.id,
            nome: i.name,
            pasta: i.dir,
            alocado: i.allocated,
            logico: i.logical,
            arquivos: i.files,
            atributos: i.flags,
            tem_filhos: i.has_children,
            ignorado: false,
            nota: String::new(),
            jogo_marcado: None,
            categoria: "desconhecido",
            seguranca: "revisar",
            dono: None,
            classe_propria: false,
        }
    }
}

fn classificar(item: &mut Item, idx: &ida_index::Index, cl: &ida_classify::Classification) {
    let v = cl.verdict(idx, item.id);
    item.categoria = v.category.key();
    item.seguranca = v.safety.key();
    item.dono = v.owner;
    item.classe_propria =
        v.inherited_from.is_none() && v.category != ida_classify::Category::Unknown;
}

#[derive(Serialize)]
struct Pagina {
    total: usize,
    alocado: u64,
    itens: Vec<Item>,
}

#[derive(Serialize)]
struct Achado {
    #[serde(flatten)]
    item: Item,
    pai: u32,
    pasta_de: String,
}

#[derive(Serialize)]
struct Busca {
    encontrados: usize,
    itens: Vec<Achado>,
}

#[derive(Serialize)]
struct Retangulo {
    id: u32,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    /// Vazio no retângulo que agrupa os itens menores.
    nome: String,
    alocado: u64,
    pasta: bool,
    tem_filhos: bool,
    /// Categoria (ADR 0013); "outros" no retângulo que agrupa os menores.
    categoria: &'static str,
}

#[tauri::command]
async fn listar_unidades() -> Vec<Unidade> {
    ida_core::drives::list()
        .into_iter()
        .map(|d| Unidade {
            letra: d.letter.to_string(),
            rotulo: d.label,
            sistema: d.filesystem,
            total: d.total,
            livre: d.free,
            midia: d.media.name(),
            removivel: d.removable,
        })
        .collect()
}

#[derive(Serialize)]
struct Rapida {
    /// "elevado", "broker" ou "indisponivel".
    modo: &'static str,
    motivo: Option<String>,
}

#[tauri::command]
async fn analise_rapida() -> Rapida {
    match session::fast_availability() {
        FastAvailability::Elevated => Rapida {
            modo: "elevado",
            motivo: None,
        },
        FastAvailability::ViaBroker => Rapida {
            modo: "broker",
            motivo: None,
        },
        FastAvailability::Unavailable(m) => Rapida {
            modo: "indisponivel",
            motivo: Some(m),
        },
    }
}

#[tauri::command]
async fn iniciar_analise(
    estado: State<'_, Estado>,
    unidade: String,
    rapida: bool,
) -> Result<(), String> {
    let letra = letra(&unidade)?;
    let metodo = if rapida {
        Method::Fast
    } else {
        Method::Standard
    };
    estado
        .0
        .lock()
        .map_err(|_| "estado indisponível".to_string())?
        .start_with(letra, metodo)
        .map_err(|e| match e {
            StartError::Busy => "já há uma análise em andamento".into(),
            StartError::UnknownDrive => "unidade não disponível para análise".into(),
        })
}

fn letra(unidade: &str) -> Result<char, String> {
    let mut c = unidade.chars();
    match (c.next(), c.next()) {
        (Some(l), None) if l.is_ascii_alphabetic() => Ok(l.to_ascii_uppercase()),
        _ => Err("informe só a letra da unidade".into()),
    }
}

/// Grava no histórico a análise `run` da unidade em `raiz`, uma vez só.
/// Devolve se esta chamada foi a que registrou.
fn registrar(dados: &Dados, run: u64, raiz: &str, entradas: u64) -> bool {
    let Ok(mut feita) = dados.registrada.lock() else {
        return false;
    };
    if *feita == run {
        return false;
    }
    *feita = run;
    if let Ok(mut c) = dados.concluida_em.lock() {
        *c = (run, agora());
    }
    let Some(l) = raiz.chars().next() else {
        return true;
    };
    // Só o espaço desta unidade: consultar todas acordaria um HD em repouso.
    let Some((total, free)) = ida_core::drives::space(l) else {
        return true;
    };
    let unix = agora();
    let ponto = Point {
        unix,
        used: total.saturating_sub(free),
        total,
        entries: entradas,
    };
    // O histórico é um extra: uma falha ao gravar não interrompe a análise.
    let _ = history::append(&dados.pasta, &format!("{l}:"), ponto);
    true
}

/// Unidade de uma raiz `X:\` (só raízes de unidade têm snapshot).
fn unidade_da_raiz(raiz: &str) -> Option<char> {
    let mut c = raiz.chars();
    let (l, dois, resto) = (c.next()?, c.next()?, c.as_str());
    (l.is_ascii_alphabetic() && dois == ':' && resto.trim_matches(['\\', '/']).is_empty())
        .then(|| l.to_ascii_uppercase())
}

/// Grava o snapshot da análise `run` numa thread à parte, depois de a tela
/// carregar: codifica sob a trava da sessão e grava fora dela. Mantém os 2
/// mais recentes da unidade.
fn salvar_snapshot(app: tauri::AppHandle, run: u64, raiz: String) {
    let Some(l) = unidade_da_raiz(&raiz) else {
        return;
    };
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(2));
        let estado = app.state::<Estado>();
        let dados = app.state::<Dados>();
        let meta_bytes = {
            let Ok(s) = estado.0.lock() else {
                return;
            };
            if s.progress().run != run {
                return; // outra análise começou
            }
            let meta = ida_store::snapshot::SnapshotMeta {
                root: format!("{l}:"),
                backend: s.method().to_owned(),
                filesystem: None,
                created_unix: std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs())
                    .unwrap_or(0),
                usn: None,
            };
            s.with_index(|idx| ida_store::snapshot::encode(&meta, idx))
                .map(|b| (meta, b))
        };
        if let Some((meta, bytes)) = meta_bytes {
            if ida_store::snapshot::write(&dados.pasta, &meta, &bytes).is_ok() {
                let _ = ida_store::snapshot::prune(&dados.pasta, &meta.root, 2);
            }
        }
    });
}

#[derive(Serialize)]
struct Ultima {
    /// Quando foi salva (segundos Unix).
    unix: u64,
}

/// Última análise salva da unidade, sem lê-la (a data vem do nome do arquivo).
#[tauri::command]
async fn ultima_analise(
    dados: State<'_, Dados>,
    unidade: String,
) -> Result<Option<Ultima>, String> {
    let l = letra(&unidade)?;
    let lista =
        ida_store::snapshot::list(&dados.pasta, &format!("{l}:")).map_err(|e| e.to_string())?;
    Ok(lista
        .last()
        .and_then(|r| ida_store::snapshot::created_from_name(r))
        .map(|unix| Ultima { unix }))
}

/// Abre a última análise salva da unidade (instantâneo, pode estar desatualizada).
#[tauri::command]
async fn abrir_ultima(
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
    unidade: String,
) -> Result<(), String> {
    let l = letra(&unidade)?;
    let lista =
        ida_store::snapshot::list(&dados.pasta, &format!("{l}:")).map_err(|e| e.to_string())?;
    let rel = lista.last().ok_or("nenhuma análise salva desta unidade")?;
    let unix = ida_store::snapshot::created_from_name(rel).unwrap_or(0);
    // Lê e valida fora da trava da sessão.
    let (meta, index) = ida_store::snapshot::load(&dados.pasta, rel).map_err(|e| e.to_string())?;
    if unidade_da_raiz(&format!("{}\\", meta.root.trim_end_matches('\\'))) != Some(l) {
        return Err("a análise salva é de outra unidade".into());
    }
    estado
        .0
        .lock()
        .map_err(|_| "estado indisponível")?
        .open_snapshot(std::path::PathBuf::from(format!("{l}:\\")), index, unix)
        .map_err(|e| match e {
            StartError::Busy => "já há uma análise em andamento".into(),
            StartError::UnknownDrive => "unidade não disponível".into(),
        })
}

#[tauri::command]
async fn historico(dados: State<'_, Dados>, unidade: String) -> Result<Vec<Ponto>, String> {
    let l = letra(&unidade)?;
    history::load(&dados.pasta, &format!("{l}:"))
        .map(|v| {
            v.into_iter()
                .map(|p| Ponto {
                    unix: p.unix,
                    usado: p.used,
                    total: p.total,
                    entradas: p.entries,
                })
                .collect()
        })
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn progresso(
    app: tauri::AppHandle,
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
) -> Result<Progresso, String> {
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let p = s.progress();
    // Uma análise de verdade (não um snapshot reaberto) entra no histórico e
    // vira o snapshot da unidade, uma vez só.
    if p.phase == Phase::Done && s.method() != "snapshot" {
        if let Some(raiz) = &p.root {
            if registrar(&dados, p.run, raiz, p.entries) {
                salvar_snapshot(app, p.run, raiz.clone());
            }
        }
    }
    let (fase, erro) = match p.phase {
        Phase::Idle => ("parado", None),
        Phase::Scanning => ("analisando", None),
        Phase::Done => ("concluido", None),
        Phase::Cancelled => ("cancelado", None),
        Phase::Failed(e) => ("falhou", Some(e)),
    };
    Ok(Progresso {
        metodo: s.method(),
        fase,
        erro,
        raiz: p.root,
        entradas: p.entries,
        bytes: p.bytes,
        segundos: p.elapsed.as_secs_f64(),
        salva_em: p.saved_at,
    })
}

#[tauri::command]
async fn cancelar(estado: State<'_, Estado>) -> Result<(), String> {
    estado.0.lock().map_err(|_| "estado indisponível")?.cancel();
    Ok(())
}

fn ordem(s: &str) -> Result<Order, String> {
    Ok(match s {
        "alocado" => Order::Allocated,
        "logico" => Order::Logical,
        "arquivos" => Order::Files,
        "nome" => Order::Name,
        _ => return Err("ordem desconhecida".into()),
    })
}

#[tauri::command]
async fn filhos(
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
    no: u32,
    ordem_por: String,
    inicio: usize,
    quantidade: usize,
) -> Result<Pagina, String> {
    let o = ordem(&ordem_por)?;
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let n = notas_atuais(&s, &dados)?;
    s.with_view(|idx, v| {
        view::children_cached(idx, &mut v.cache, no, o, inicio, quantidade).map(|p| Pagina {
            total: p.total,
            alocado: p.allocated,
            itens: p
                .items
                .into_iter()
                .map(|i| {
                    let mut it = Item::from(i);
                    marcar(&mut it, &n);
                    classificar(&mut it, idx, &v.classes);
                    it
                })
                .collect(),
        })
    })
    .ok_or("nenhuma análise concluída")?
    .ok_or_else(|| "item inexistente".into())
}

#[tauri::command]
async fn posicao(
    estado: State<'_, Estado>,
    no: u32,
    ordem_por: String,
    filho: u32,
) -> Result<Option<usize>, String> {
    let o = ordem(&ordem_por)?;
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    s.with_view(|idx, v| view::position(idx, &mut v.cache, no, o, filho))
        .ok_or_else(|| "nenhuma análise concluída".into())
}

#[tauri::command]
async fn buscar(
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
    no: u32,
    texto: String,
    tipo: String,
    minimo: u64,
    categoria: Option<String>,
) -> Result<Busca, String> {
    let categoria = match categoria.as_deref() {
        None | Some("") => None,
        Some(k) => Some(
            ida_classify::CATEGORIES
                .into_iter()
                .find(|c| c.key() == k)
                .ok_or("categoria desconhecida")?,
        ),
    };
    let kind = match tipo.as_str() {
        "tudo" => view::Kind::All,
        "pastas" => view::Kind::Dirs,
        "arquivos" => view::Kind::Files,
        _ => return Err("tipo desconhecido".into()),
    };
    let filtro = view::Filter {
        text: &texto,
        kind,
        min_allocated: minimo,
    };
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let n = notas_atuais(&s, &dados)?;
    s.with_view(|idx, v| {
        let achados = match categoria {
            None => view::search(idx, no, filtro, view::MAX_RESULTS),
            Some(c) => {
                let cats = v.categories(idx);
                view::search_where(idx, no, filtro, view::MAX_RESULTS, |n| {
                    cats[n as usize] == c
                })
            }
        };
        achados.map(|r| Busca {
            encontrados: r.matches,
            itens: r
                .items
                .into_iter()
                .map(|f| {
                    let mut item = Item::from(f.item);
                    marcar(&mut item, &n);
                    classificar(&mut item, idx, &v.classes);
                    Achado {
                        item,
                        pai: f.parent,
                        pasta_de: f.folder,
                    }
                })
                .collect(),
        })
    })
    .ok_or("nenhuma análise concluída")?
    .ok_or_else(|| "busca inválida".into())
}

#[derive(Serialize)]
struct LinhaArvore {
    #[serde(flatten)]
    item: Item,
    nivel: u16,
    posicao: u32,
    irmaos: u32,
    aberta: bool,
    /// Item de nível 0 que contém a linha (retângulo do treemap).
    topo: u32,
    pai: u32,
    /// Espaço alocado da pasta que contém o item (base da porcentagem).
    pai_alocado: u64,
}

#[derive(Serialize)]
struct EstadoArvore {
    total: usize,
    /// Espaço alocado da pasta de cima.
    alocado: u64,
    /// Linha de `foco`, quando pedido e visível.
    posicao: Option<usize>,
}

fn estado_arvore(
    idx: &ida_index::Index,
    t: &ida_core::tree::Tree,
    foco: Option<u32>,
) -> EstadoArvore {
    EstadoArvore {
        total: t.len(),
        alocado: idx.totals(t.root()).allocated,
        posicao: foco.and_then(|f| t.position(f)),
    }
}

/// Põe `no` no alto da árvore (na ordem dada) e, com `foco`, abre o caminho
/// até ele para que fique visível.
#[tauri::command]
async fn arvore(
    estado: State<'_, Estado>,
    no: u32,
    ordem_por: String,
    foco: Option<u32>,
) -> Result<EstadoArvore, String> {
    let o = ordem(&ordem_por)?;
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    s.with_view(|idx, v| {
        let t = match &mut v.tree {
            Some(t) => {
                t.set_order(idx, o);
                if !t.set_root(idx, no) {
                    return None;
                }
                t
            }
            slot => slot.insert(ida_core::tree::Tree::new(idx, no, o)?),
        };
        if let Some(f) = foco {
            // Abre os ancestrais de `foco` abaixo de `no`, de cima para baixo.
            let caminho = view::trail(idx, f).unwrap_or_default();
            if let Some(i) = caminho.iter().position(|(id, _)| *id == no) {
                for (id, _) in &caminho[i + 1..caminho.len().saturating_sub(1)] {
                    t.set_expanded(idx, *id, true);
                }
            }
        }
        Some(estado_arvore(idx, t, foco))
    })
    .ok_or("nenhuma análise concluída")?
    .ok_or_else(|| "item inexistente".into())
}

#[tauri::command]
async fn arvore_linhas(
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
    inicio: usize,
    quantidade: usize,
) -> Result<Vec<LinhaArvore>, String> {
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let n = notas_atuais(&s, &dados)?;
    s.with_view(|idx, v| {
        let t = v.tree.as_ref()?;
        Some(
            t.rows(inicio, quantidade.min(view::MAX_PAGE))
                .iter()
                .map(|r| {
                    let mut item = Item::from(view::item(idx, r.id));
                    marcar(&mut item, &n);
                    classificar(&mut item, idx, &v.classes);
                    LinhaArvore {
                        item,
                        nivel: r.depth,
                        posicao: r.pos,
                        irmaos: r.siblings,
                        aberta: t.is_expanded(r.id),
                        topo: r.top,
                        pai: idx.parent(r.id).unwrap_or(0),
                        pai_alocado: idx
                            .parent(r.id)
                            .map(|p| idx.totals(p).allocated)
                            .unwrap_or(0),
                    }
                })
                .collect(),
        )
    })
    .ok_or("nenhuma análise concluída")?
    .ok_or_else(|| "árvore não iniciada".into())
}

#[tauri::command]
async fn arvore_abrir(
    estado: State<'_, Estado>,
    no: u32,
    aberta: bool,
) -> Result<EstadoArvore, String> {
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    s.with_view(|idx, v| {
        let t = v.tree.as_mut()?;
        t.set_expanded(idx, no, aberta);
        Some(estado_arvore(idx, t, Some(no)))
    })
    .ok_or("nenhuma análise concluída")?
    .ok_or_else(|| "árvore não iniciada".into())
}

#[derive(Serialize)]
struct Save {
    pasta: String,
    /// Espaço medido, quando a pasta está na unidade analisada (ou na análise
    /// salva da unidade dela).
    tamanho: Option<u64>,
    como: &'static str,
    /// Medido numa análise salva de outra unidade (segundos Unix).
    salva_em: Option<u64>,
}

#[derive(Serialize)]
struct ModJogo {
    pasta: String,
    /// "Mods", "Script Extender (SKSE)"...
    oque: String,
    como: &'static str,
    tamanho: Option<u64>,
    /// Medido numa análise salva de outra unidade (segundos Unix).
    salva_em: Option<u64>,
}

#[derive(Serialize)]
struct Jogo {
    nome: String,
    /// Launcher ("Steam"...) ou "Sem launcher".
    launcher: &'static str,
    id: String,
    /// "jogo", "app" ou "compartilhado".
    tipo: &'static str,
    pasta: String,
    /// Como um jogo sem launcher foi reconhecido (motor, Game Bar).
    via: Option<String>,
    /// "alta" ou "media".
    confianca: &'static str,
    /// Tamanho informado pelo launcher (bytes).
    tamanho_declarado: Option<u64>,
    /// Última vez jogado (segundos Unix), se o launcher informa.
    ultimo_uso: Option<u64>,
    /// Item do índice, quando a análise atual contém a pasta.
    no: Option<u32>,
    pai: Option<u32>,
    /// Espaço no disco medido pela análise.
    tamanho_indice: Option<u64>,
    /// Mods e caches do jogo fora da pasta dele (medidos).
    extras: u64,
    saves: Vec<Save>,
    mods: Vec<ModJogo>,
    fonte: String,
}

fn confianca(c: ida_classify::Confidence) -> &'static str {
    match c {
        ida_classify::Confidence::High => "alta",
        ida_classify::Confidence::Medium => "media",
        ida_classify::Confidence::Low => "baixa",
    }
}

/// Jogos dos launchers e sem launcher (motor e Game Bar), com tamanho e
/// saves medidos quando a análise atual contém as pastas.
#[tauri::command]
async fn jogos(estado: State<'_, Estado>, dados: State<'_, Dados>) -> Result<Vec<Jogo>, String> {
    use ida_identify::claims::locate;
    use ida_identify::games::{self, Kind};
    #[cfg(windows)]
    let (found, gamebar) = (
        games::find(&ida_identify::System),
        ida_identify::gamebar::recognized(&ida_identify::System),
    );
    #[cfg(not(windows))]
    let (found, gamebar) = (games::Found::default(), Vec::new());
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let raiz = s.root().map(|r| r.to_string_lossy().into_owned());
    let r = raiz.as_deref().unwrap_or("");
    // Jogos sem launcher e saves: da análise, se houver; senão, do Game Bar.
    type Soltos = Vec<(String, String, Option<u32>)>;
    type Pastas = (
        Vec<ida_identify::saves::Save>,
        Vec<ida_identify::mods::ModFolder>,
    );
    let (loose, (saves_ident, mods_ident)): (Soltos, Pastas) = s
        .with_view(|_, v| {
            (
                v.identified
                    .loose
                    .iter()
                    .map(|g| (g.name.clone(), g.via.clone(), Some(g.node)))
                    .collect(),
                (v.identified.saves.clone(), v.identified.mods.clone()),
            )
        })
        .unwrap_or_else(|| {
            let loose: Vec<_> = gamebar
                .iter()
                .map(|g| {
                    let n = g
                        .root
                        .to_string_lossy()
                        .rsplit('\\')
                        .next()
                        .unwrap_or_default()
                        .to_owned();
                    (
                        n,
                        format!(
                            "reconhecido pelo Windows como jogo (Game Bar: {})",
                            g.source
                        ),
                        None,
                    )
                })
                .collect();
            #[cfg(windows)]
            let saves = {
                let known: Vec<ida_identify::saves::Known> = found
                    .games
                    .iter()
                    .filter(|g| g.kind == Kind::Game)
                    .map(|g| {
                        (
                            g.name.clone(),
                            g.location
                                .to_string_lossy()
                                .rsplit('\\')
                                .next()
                                .unwrap_or_default()
                                .to_owned(),
                        )
                    })
                    .chain(loose.iter().map(|(n, _, _)| (n.clone(), n.clone())))
                    .map(|(name, folder)| ida_identify::saves::Known {
                        name,
                        folder,
                        project: None,
                    })
                    .collect();
                ida_identify::saves::find(&ida_identify::System, &known)
            };
            #[cfg(not(windows))]
            let saves = Vec::new();
            #[cfg(windows)]
            let mods = {
                let installed: Vec<(String, std::path::PathBuf)> = found
                    .games
                    .iter()
                    .filter(|g| g.kind == Kind::Game)
                    .map(|g| (g.name.clone(), g.location.clone()))
                    .collect();
                ida_identify::mods::known(&ida_identify::System, &installed)
            };
            #[cfg(not(windows))]
            let mods = Vec::new();
            (loose, (saves, mods))
        });
    let medir = |p: &std::path::Path| -> Option<(u32, Option<u32>, u64)> {
        s.with_index(|idx| {
            let n = locate(idx, r, p)?;
            Some((n, idx.parent(n), idx.totals(n).allocated))
        })
        .flatten()
    };
    let saves_de = |nome: &str| -> Vec<Save> {
        saves_ident
            .iter()
            .filter(|x| x.game == nome)
            .map(|x| Save {
                pasta: x.location.display().to_string(),
                tamanho: medir(&x.location).map(|m| m.2),
                como: x.how,
                salva_em: None,
            })
            .collect()
    };
    let mods_de = |nome: &str| -> Vec<ModJogo> {
        mods_ident
            .iter()
            .filter(|x| x.game == nome)
            .map(|x| ModJogo {
                pasta: x.location.display().to_string(),
                oque: x.what.clone(),
                como: x.how,
                tamanho: medir(&x.location).map(|m| m.2),
                salva_em: None,
            })
            .collect()
    };
    let mut out: Vec<Jogo> = found
        .games
        .iter()
        .map(|g| {
            let m = medir(&g.location);
            let extras = found
                .parts
                .iter()
                .filter(|p| p.game == g.name)
                .filter_map(|p| medir(&p.location))
                .map(|x| x.2)
                .sum::<u64>();
            Jogo {
                nome: g.name.clone(),
                launcher: g.launcher.name(),
                id: g.id.clone(),
                tipo: match g.kind {
                    Kind::Game => "jogo",
                    Kind::App => "app",
                    Kind::Shared => "compartilhado",
                },
                pasta: g.location.display().to_string(),
                via: None,
                confianca: confianca(g.confidence),
                tamanho_declarado: g.declared_size,
                ultimo_uso: g.last_played,
                no: m.map(|x| x.0),
                pai: m.and_then(|x| x.1),
                tamanho_indice: m.map(|x| x.2),
                extras: if m.is_some() { extras } else { 0 },
                saves: saves_de(&g.name),
                mods: mods_de(&g.name),
                fonte: g.source.clone(),
            }
        })
        .collect();
    for (nome, via, no) in loose {
        let info = no.and_then(|n| {
            s.with_index(|idx| (idx.path(n, '\\'), idx.parent(n), idx.totals(n).allocated))
        });
        out.push(Jogo {
            saves: saves_de(&nome),
            mods: mods_de(&nome),
            nome,
            launcher: "Sem launcher",
            id: String::new(),
            tipo: "jogo",
            pasta: info.as_ref().map(|i| i.0.clone()).unwrap_or_default(),
            via: Some(via.clone()),
            confianca: "media",
            tamanho_declarado: None,
            ultimo_uso: None,
            no,
            pai: info.as_ref().and_then(|i| i.1),
            tamanho_indice: info.map(|i| i.2),
            extras: 0,
            fonte: via,
        });
    }
    let atual = raiz.as_deref().and_then(unidade_da_raiz);
    drop(s);
    completar_com_salvas(&dados, atual, &mut out);
    out.sort_by_key(|j| std::cmp::Reverse(j.tamanho_indice.or(j.tamanho_declarado).unwrap_or(0)));
    Ok(out)
}

/// Mods e saves em outras unidades: medidos nas análises salvas delas (sem
/// reler o disco), e gerenciadores de mods achados nelas ("Mods de X" em D:).
fn completar_com_salvas(dados: &Dados, atual: Option<char>, jogos: &mut [Jogo]) {
    use ida_identify::claims::locate;
    for l in 'A'..='Z' {
        if Some(l) == atual {
            continue;
        }
        let raiz = format!("{l}:");
        let Some(rel) = ida_store::snapshot::list(&dados.pasta, &raiz)
            .ok()
            .and_then(|v| v.last().cloned())
        else {
            continue;
        };
        let Ok((_, idx)) = ida_store::snapshot::load(&dados.pasta, &rel) else {
            continue;
        };
        let quando = ida_store::snapshot::created_from_name(&rel);
        let raiz_abs = format!("{l}:\\");
        for j in jogos.iter_mut() {
            for sv in j.saves.iter_mut().filter(|x| x.tamanho.is_none()) {
                if let Some(n) = locate(&idx, &raiz_abs, std::path::Path::new(&sv.pasta)) {
                    sv.tamanho = Some(idx.totals(n).allocated);
                    sv.salva_em = quando;
                }
            }
            for m in j.mods.iter_mut().filter(|x| x.tamanho.is_none()) {
                if let Some(n) = locate(&idx, &raiz_abs, std::path::Path::new(&m.pasta)) {
                    m.tamanho = Some(idx.totals(n).allocated);
                    m.salva_em = quando;
                }
            }
        }
        #[cfg(windows)]
        let src: Option<&dyn ida_identify::Sources> = Some(&ida_identify::System);
        #[cfg(not(windows))]
        let src: Option<&dyn ida_identify::Sources> = None;
        for (node, game, how) in ida_identify::mods::managers_in_index(&idx, src) {
            let k = ida_identify::key_of(&game);
            let pasta = idx.path(node, '\\');
            if let Some(j) = jogos
                .iter_mut()
                .find(|j| ida_identify::key_of(&j.nome) == k)
            {
                if !j.mods.iter().any(|m| m.pasta.eq_ignore_ascii_case(&pasta)) {
                    j.mods.push(ModJogo {
                        pasta,
                        oque: format!("Mods ({how})"),
                        como: how,
                        tamanho: Some(idx.totals(node).allocated),
                        salva_em: quando,
                    });
                }
            }
        }
    }
}

#[derive(Serialize)]
struct Motivo {
    /// "embutida", "usuario", "provedor", "regra" ou "heuristica".
    camada: &'static str,
    /// "alta", "media" ou "baixa".
    confianca: &'static str,
    texto: String,
    fonte: String,
}

#[derive(Serialize)]
struct Porque {
    categoria: &'static str,
    seguranca: &'static str,
    dono: Option<String>,
    /// Item de onde a classificação veio, quando herdada: (id, caminho).
    herdado_de: Option<(u32, String)>,
    motivos: Vec<Motivo>,
}

/// "Por que essa classificação?": a decisão e as evidências de um item.
#[tauri::command]
async fn porque(estado: State<'_, Estado>, no: u32) -> Result<Porque, String> {
    use ida_classify::{Confidence, Layer};
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    s.with_view(|idx, v| {
        if (no as usize) >= idx.len() {
            return None;
        }
        let d = v.classes.verdict(idx, no);
        Some(Porque {
            categoria: d.category.key(),
            seguranca: d.safety.key(),
            dono: d.owner,
            herdado_de: d.inherited_from.map(|h| (h, idx.path(h, '\\'))),
            motivos: d
                .reasons
                .into_iter()
                .map(|e| Motivo {
                    camada: match e.layer {
                        Layer::BuiltIn => "embutida",
                        Layer::User => "usuario",
                        Layer::Provider => "provedor",
                        Layer::Rule => "regra",
                        Layer::Heuristic => "heuristica",
                    },
                    confianca: match e.confidence {
                        Confidence::High => "alta",
                        Confidence::Medium => "media",
                        Confidence::Low => "baixa",
                    },
                    texto: e.what,
                    fonte: e.source,
                })
                .collect(),
        })
    })
    .ok_or("nenhuma análise concluída")?
    .ok_or_else(|| "item inexistente".into())
}

#[derive(Serialize)]
struct Anotacao {
    ignorado: bool,
    nota: String,
    jogo_marcado: Option<bool>,
}

/// Marca `no` como ignorado e/ou guarda uma nota; os dois vazios apagam a
/// anotação. Vale para as próximas análises (pelo caminho do item).
#[tauri::command]
async fn anotar(
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
    no: u32,
    ignorado: bool,
    nota: String,
    jogo: Option<bool>,
) -> Result<Anotacao, String> {
    if nota.chars().count() > notes::MAX_TEXT * 4 {
        return Err("nota longa demais".into());
    }
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let mut n = notas_atuais(&s, &dados)?;
    let caminho = s
        .with_index(|idx| view::relative_path(idx, no))
        .ok_or("nenhuma análise concluída")?
        .filter(|c| !c.is_empty())
        .ok_or("item inexistente")?;
    let nota = Note {
        path: caminho,
        ignored: ignorado,
        text: notes::clean_text(&nota),
        game: jogo,
    };
    let raiz = n.raiz.clone();
    notes::set(&dados.pasta, &raiz, nota.clone()).map_err(|e| e.to_string())?;
    let r = Anotacao {
        ignorado: nota.ignored,
        nota: nota.text.clone(),
        jogo_marcado: nota.game,
    };
    let mudou_jogo = n.por_no.get(&no).and_then(|x| x.game) != nota.game;
    if nota.is_empty() {
        n.por_no.remove(&no);
    } else {
        n.por_no.insert(no, nota);
    }
    if mudou_jogo {
        aplicar_marcas(&s, &n);
    }
    Ok(r)
}

#[tauri::command]
async fn trilha(estado: State<'_, Estado>, no: u32) -> Result<Vec<(u32, String)>, String> {
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    s.with_index(|idx| view::trail(idx, no))
        .ok_or("nenhuma análise concluída")?
        .ok_or_else(|| "item inexistente".into())
}

#[tauri::command]
async fn treemap(
    estado: State<'_, Estado>,
    no: u32,
    largura: f64,
    altura: f64,
) -> Result<Vec<Retangulo>, String> {
    if !(0.0..=10_000.0).contains(&largura) || !(0.0..=10_000.0).contains(&altura) {
        return Err("tamanho inválido".into());
    }
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    s.with_view(|idx, v| {
        view::treemap(idx, no, largura, altura).map(|t| {
            t.into_iter()
                .map(|r| {
                    let proprio = r.id != view::OTHERS;
                    Retangulo {
                        id: r.id,
                        x: r.x,
                        y: r.y,
                        w: r.w,
                        h: r.h,
                        nome: if proprio {
                            idx.name(r.id).to_owned()
                        } else {
                            String::new()
                        },
                        alocado: r.size,
                        pasta: proprio && idx.is_dir(r.id),
                        tem_filhos: proprio && idx.children(r.id).next().is_some(),
                        categoria: if proprio {
                            v.classes.verdict(idx, r.id).category.key()
                        } else {
                            "outros"
                        },
                    }
                })
                .collect()
        })
    })
    .ok_or("nenhuma análise concluída")?
    .ok_or_else(|| "item inexistente".into())
}

#[derive(Serialize)]
struct Bloco {
    no: u32,
    pai: Option<u32>,
    /// Caminho a partir da raiz da análise.
    pasta: String,
    categoria: &'static str,
    seguranca: &'static str,
    dono: Option<String>,
    oque: String,
    tamanho: u64,
}

#[derive(Serialize)]
struct Resumo {
    total: u64,
    /// Na ordem de `ida_classify::CATEGORIES`.
    categorias: Vec<(&'static str, u64)>,
    /// Os maiores blocos de cada categoria (até 12), do maior para o menor.
    blocos: Vec<Bloco>,
    /// Lixeira na raiz da unidade: (nó, bytes).
    lixeira: Option<(u32, u64)>,
}

fn bloco(idx: &ida_index::Index, b: &ida_classify::Block) -> Bloco {
    Bloco {
        no: b.node,
        pai: idx.parent(b.node),
        pasta: idx.path(b.node, '\\'),
        categoria: b.category.key(),
        seguranca: b.safety.key(),
        dono: b.owner.clone(),
        oque: b.what.clone(),
        tamanho: b.bytes,
    }
}

/// Espaço por categoria e os maiores blocos de cada uma (Painel).
#[tauri::command]
async fn resumo(estado: State<'_, Estado>) -> Result<Resumo, String> {
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    s.with_view(|idx, v| {
        let total = idx.totals(ida_index::Index::ROOT).allocated;
        let lixeira = idx
            .find_child(ida_index::Index::ROOT, "$Recycle.Bin")
            .map(|n| (n, idx.totals(n).allocated));
        let br = v.breakdown(idx);
        let mut contagem = [0usize; 8];
        let blocos = br
            .blocks
            .iter()
            .filter(|b| {
                let k = &mut contagem[b.category.index()];
                *k += 1;
                *k <= 12
            })
            .map(|b| bloco(idx, b))
            .collect();
        Resumo {
            total,
            categorias: ida_classify::CATEGORIES
                .iter()
                .map(|c| (c.key(), br.bytes[c.index()]))
                .collect(),
            blocos,
            lixeira,
        }
    })
    .ok_or_else(|| "nenhuma análise concluída".into())
}

#[derive(Serialize)]
struct Aplicativo {
    nome: String,
    /// "programa" ou "componente".
    categoria: &'static str,
    /// A mais restritiva das pastas.
    seguranca: &'static str,
    #[serde(skip)]
    nivel: ida_classify::Safety,
    oque: String,
    tamanho: u64,
    pastas: Vec<Bloco>,
}

/// Programas e componentes compartilhados da análise atual, um por dono.
#[tauri::command]
async fn aplicativos(estado: State<'_, Estado>) -> Result<Vec<Aplicativo>, String> {
    use ida_classify::Category;
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    s.with_view(|idx, v| {
        let mut por_dono: Vec<Aplicativo> = Vec::new();
        let mut onde: HashMap<String, usize> = HashMap::new();
        for b in v
            .breakdown(idx)
            .blocks
            .iter()
            .filter(|b| matches!(b.category, Category::Program | Category::SharedComponent))
        {
            let nome = b
                .owner
                .clone()
                .unwrap_or_else(|| idx.name(b.node).to_owned());
            let i = *onde.entry(nome.clone()).or_insert_with(|| {
                por_dono.push(Aplicativo {
                    nome,
                    categoria: b.category.key(),
                    seguranca: b.safety.key(),
                    nivel: b.safety,
                    oque: b.what.clone(),
                    tamanho: 0,
                    pastas: Vec::new(),
                });
                por_dono.len() - 1
            });
            let a = &mut por_dono[i];
            a.tamanho += b.bytes;
            a.nivel = a.nivel.max(b.safety);
            a.seguranca = a.nivel.key();
            a.pastas.push(bloco(idx, b));
        }
        por_dono.sort_by(|a, b| b.tamanho.cmp(&a.tamanho).then(a.nome.cmp(&b.nome)));
        por_dono
    })
    .ok_or_else(|| "nenhuma análise concluída".into())
}

// ------------------------------------------------------------ Diagnóstico (Fase 4)

#[derive(Clone, Serialize)]
struct Mudanca {
    /// "cresceu", "diminuiu", "novo" ou "removido".
    tipo: &'static str,
    pasta: String,
    no: Option<u32>,
    pai: Option<u32>,
    e_pasta: bool,
    antes: u64,
    depois: u64,
}

#[derive(Clone, Serialize)]
struct Mudancas {
    /// Quando foi a análise anterior (segundos Unix).
    desde: u64,
    antes: u64,
    depois: u64,
    itens: Vec<Mudanca>,
}

/// Menor mudança mostrada sozinha.
const MUDANCA_MINIMA: u64 = 50 * 1024 * 1024;

/// O que mudou desde a análise salva anterior da mesma unidade (`None` se
/// não houver uma).
fn calcular_mudancas(estado: &Estado, dados: &Dados) -> Result<Option<Mudancas>, String> {
    let (run, letra_atual, referencia) = {
        let s = estado.0.lock().map_err(|_| "estado indisponível")?;
        let p = s.progress();
        if p.phase != Phase::Done {
            return Err("nenhuma análise concluída".into());
        }
        let Some(l) = p.root.as_deref().and_then(unidade_da_raiz) else {
            return Ok(None); // só unidades inteiras têm snapshot
        };
        let referencia = match p.saved_at {
            Some(t) => t,
            None => {
                let c = *dados
                    .concluida_em
                    .lock()
                    .map_err(|_| "estado indisponível")?;
                if c.0 != p.run {
                    return Err("análise ainda não registrada".into());
                }
                c.1
            }
        };
        (p.run, l, referencia)
    };
    if let Some((r, m)) = dados
        .mudancas
        .lock()
        .map_err(|_| "estado indisponível")?
        .as_ref()
    {
        if *r == run {
            return Ok(m.clone());
        }
    }
    let lista = ida_store::snapshot::list(&dados.pasta, &format!("{letra_atual}:"))
        .map_err(|e| e.to_string())?;
    let anterior = lista.iter().rev().find_map(|rel| {
        let t = ida_store::snapshot::created_from_name(rel)?;
        (t < referencia).then_some((rel, t))
    });
    let resultado = match anterior {
        None => None,
        Some((rel, desde)) => {
            // Lê e valida fora da trava da sessão.
            let (_, velho) =
                ida_store::snapshot::load(&dados.pasta, rel).map_err(|e| e.to_string())?;
            let s = estado.0.lock().map_err(|_| "estado indisponível")?;
            if s.progress().run != run {
                return Err("outra análise começou".into());
            }
            s.with_index(|idx| {
                let d = ida_core::diff::diff(&velho, idx, MUDANCA_MINIMA, 30);
                Mudancas {
                    desde,
                    antes: d.before_total,
                    depois: d.after_total,
                    itens: d
                        .changes
                        .into_iter()
                        .map(|c| Mudanca {
                            tipo: match c.kind {
                                ida_core::diff::Kind::Grew => "cresceu",
                                ida_core::diff::Kind::Shrank => "diminuiu",
                                ida_core::diff::Kind::New => "novo",
                                ida_core::diff::Kind::Gone => "removido",
                            },
                            pai: c.node.and_then(|n| idx.parent(n)),
                            no: c.node,
                            pasta: c.path,
                            e_pasta: c.dir,
                            antes: c.before,
                            depois: c.after,
                        })
                        .collect(),
                }
            })
        }
    };
    *dados.mudancas.lock().map_err(|_| "estado indisponível")? = Some((run, resultado.clone()));
    Ok(resultado)
}

#[tauri::command]
async fn mudancas(app: tauri::AppHandle) -> Result<Option<Mudancas>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        calcular_mudancas(&app.state::<Estado>(), &app.state::<Dados>())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
struct Alerta {
    /// `ida_core::alerts::Kind::key`.
    tipo: &'static str,
    no: Option<u32>,
    pai: Option<u32>,
    pasta: String,
    medido: u64,
    referencia: Option<u64>,
    rotulo: String,
    fonte: String,
    dias: Option<u64>,
}

/// Alertas com referência da análise atual (ADR 0014).
#[tauri::command]
async fn alertas(
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
) -> Result<Vec<Alerta>, String> {
    use ida_core::alerts::{self, DeclaredGame};
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let raiz = s
        .root()
        .map(|r| r.to_string_lossy().into_owned())
        .unwrap_or_default();
    let historico = unidade_da_raiz(&raiz)
        .map(|l| history::load(&dados.pasta, &format!("{l}:")).unwrap_or_default())
        .unwrap_or_default();
    s.with_view(|idx, v| {
        let cats = v.categories(idx).to_vec();
        let jogos: Vec<DeclaredGame> = v
            .identified
            .games
            .iter()
            .filter_map(|g| {
                Some(DeclaredGame {
                    name: &g.name,
                    launcher: g.launcher.name(),
                    node: ida_identify::claims::locate(idx, &raiz, &g.location)?,
                    declared: g.declared_size?,
                })
            })
            .collect();
        let pacote = ida_rules::active();
        let regras = ida_rules::matches(idx, &v.identified.context, &pacote);
        let mut todos = alerts::larger_than_declared(idx, &jogos);
        todos.extend(alerts::above_expected(idx, &regras));
        todos.extend(alerts::fast_growth(&historico, agora(), &raiz));
        todos.extend(alerts::unowned_program_data(
            idx,
            &cats,
            &v.identified.context,
        ));
        todos.extend(alerts::old_large_files(idx, &cats, agora()));
        todos
            .into_iter()
            .map(|a| Alerta {
                tipo: a.kind.key(),
                pai: a.node.and_then(|n| idx.parent(n)),
                no: a.node,
                pasta: a.path,
                medido: a.measured,
                referencia: a.reference,
                rotulo: a.label,
                fonte: a.source,
                dias: a.days,
            })
            .collect()
    })
    .ok_or_else(|| "nenhuma análise concluída".into())
}

#[derive(Serialize)]
struct ArquivoDup {
    no: u32,
    pai: Option<u32>,
    pasta: String,
}

#[derive(Serialize)]
struct GrupoDup {
    /// Categoria do primeiro arquivo (seus arquivos, cache...).
    categoria: &'static str,
    tamanho: u64,
    recuperavel: u64,
    arquivos: Vec<ArquivoDup>,
}

#[derive(Serialize)]
struct EstadoDup {
    /// "parado", "procurando", "pronto", "cancelado" ou "falhou".
    fase: &'static str,
    candidatos: usize,
    /// 1: começo e fim dos arquivos; 2: arquivos inteiros.
    etapa: u64,
    feitos: u64,
    total: u64,
    bytes_lidos: u64,
    bytes_total: u64,
    /// Os 200 grupos que mais ocupam em cópias.
    grupos: Vec<GrupoDup>,
    quantos_grupos: usize,
    recuperavel: u64,
    ilegiveis: usize,
    erro: Option<String>,
}

/// Procura duplicados na análise atual, numa thread com E/S em segundo plano.
#[tauri::command]
async fn duplicados_iniciar(app: tauri::AppHandle) -> Result<(), String> {
    use std::sync::atomic::AtomicBool;
    let estado = app.state::<Estado>();
    let dados = app.state::<Dados>();
    let (run, cands) = {
        let s = estado.0.lock().map_err(|_| "estado indisponível")?;
        let p = s.progress();
        if p.phase != Phase::Done {
            return Err("nenhuma análise concluída".into());
        }
        let c = s
            .with_view(|idx, v| {
                let cats = v.categories(idx).to_vec();
                ida_core::dups::candidates(idx, &cats)
            })
            .ok_or("nenhuma análise concluída")?;
        (p.run, c)
    };
    let (progresso, cancelar) = {
        let mut d = dados.duplicados.lock().map_err(|_| "estado indisponível")?;
        if d.fase == "procurando" {
            return Err("a busca de duplicados já está em andamento".into());
        }
        *d = Duplicados {
            run,
            fase: "procurando",
            candidatos: cands.len(),
            progresso: Arc::new(ida_core::dups::Progress::default()),
            cancelar: Arc::new(AtomicBool::new(false)),
            resultado: None,
            erro: None,
        };
        (d.progresso.clone(), d.cancelar.clone())
    };
    let h = app.clone();
    std::thread::spawn(move || {
        let r = ida_core::dups::find_on_disk(cands, &cancelar, &progresso);
        let dados = h.state::<Dados>();
        if let Ok(mut d) = dados.duplicados.lock() {
            if d.run != run {
                return;
            }
            match r {
                Ok(o) => {
                    d.fase = "pronto";
                    d.resultado = Some(o);
                }
                Err(_) => d.fase = "cancelado",
            }
        };
    });
    Ok(())
}

#[tauri::command]
async fn duplicados_estado(
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
) -> Result<EstadoDup, String> {
    use std::sync::atomic::Ordering::Relaxed;
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let run = s.progress().run;
    let d = dados.duplicados.lock().map_err(|_| "estado indisponível")?;
    let mesmo = d.run == run && !d.fase.is_empty();
    let p = &d.progresso;
    let mut e = EstadoDup {
        fase: if mesmo { d.fase } else { "parado" },
        candidatos: if mesmo { d.candidatos } else { 0 },
        etapa: p.stage.load(Relaxed),
        feitos: p.files_done.load(Relaxed),
        total: p.files_total.load(Relaxed),
        bytes_lidos: p.bytes_read.load(Relaxed),
        bytes_total: p.bytes_total.load(Relaxed),
        grupos: Vec::new(),
        quantos_grupos: 0,
        recuperavel: 0,
        ilegiveis: 0,
        erro: d.erro.clone(),
    };
    if let (true, Some(o)) = (mesmo, d.resultado.as_ref()) {
        e.quantos_grupos = o.groups.len();
        e.recuperavel = o.groups.iter().map(|g| g.reclaimable()).sum();
        e.ilegiveis = o.unreadable;
        e.grupos = s
            .with_view(|idx, v| {
                let cats = v.categories(idx);
                o.groups
                    .iter()
                    .take(200)
                    .map(|g| GrupoDup {
                        categoria: cats
                            .get(g.nodes[0] as usize)
                            .map_or("desconhecido", |c| c.key()),
                        tamanho: g.size,
                        recuperavel: g.reclaimable(),
                        arquivos: g
                            .nodes
                            .iter()
                            .map(|&n| ArquivoDup {
                                no: n,
                                pai: idx.parent(n),
                                pasta: idx.path(n, '\\'),
                            })
                            .collect(),
                    })
                    .collect()
            })
            .unwrap_or_default();
    }
    Ok(e)
}

#[tauri::command]
async fn duplicados_cancelar(dados: State<'_, Dados>) -> Result<(), String> {
    let d = dados.duplicados.lock().map_err(|_| "estado indisponível")?;
    d.cancelar.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

#[derive(Serialize)]
struct Download {
    seq: u64,
    ok: bool,
    arquivo: String,
}

/// Último download terminado (para a interface dizer onde o relatório foi salvo).
#[tauri::command]
async fn ultimo_download(dados: State<'_, Dados>) -> Result<Download, String> {
    let d = dados.download.lock().map_err(|_| "estado indisponível")?;
    Ok(Download {
        seq: d.0,
        ok: d.1,
        arquivo: d.2.clone(),
    })
}

// ------------------------------------------------------------ Plano (Fase 5, simulação)

/// Itens do plano da análise atual (um plano de outra análise não vale).
fn itens_do_plano(estado: &Estado, dados: &Dados) -> Result<(u64, Vec<u32>), String> {
    let run = estado
        .0
        .lock()
        .map_err(|_| "estado indisponível")?
        .progress()
        .run;
    let mut p = dados.plano.lock().map_err(|_| "estado indisponível")?;
    if p.0 != run {
        *p = (run, Vec::new());
    }
    Ok((run, p.1.clone()))
}

/// Põe ou tira um item do plano; devolve os itens.
#[tauri::command]
async fn plano_alternar(
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
    no: u32,
) -> Result<Vec<u32>, String> {
    let (run, _) = itens_do_plano(&estado, &dados)?;
    let valido = estado
        .0
        .lock()
        .map_err(|_| "estado indisponível")?
        .with_index(|idx| (no as usize) < idx.len() && no != ida_index::Index::ROOT)
        .unwrap_or(false);
    if !valido {
        return Err("item inexistente".into());
    }
    let mut p = dados.plano.lock().map_err(|_| "estado indisponível")?;
    if p.0 == run {
        match p.1.iter().position(|&x| x == no) {
            Some(i) => {
                p.1.remove(i);
            }
            None if p.1.len() < 10_000 => p.1.push(no),
            None => return Err("plano grande demais".into()),
        }
    }
    Ok(p.1.clone())
}

#[tauri::command]
async fn plano_itens(
    estado: State<'_, Estado>,
    dados: State<'_, Dados>,
) -> Result<Vec<u32>, String> {
    Ok(itens_do_plano(&estado, &dados)?.1)
}

#[tauri::command]
async fn plano_limpar(dados: State<'_, Dados>) -> Result<(), String> {
    dados
        .plano
        .lock()
        .map_err(|_| "estado indisponível")?
        .1
        .clear();
    Ok(())
}

#[derive(Serialize)]
struct Checagem {
    /// Número do validador no ADR 0015.
    n: u8,
    ok: bool,
    nota: String,
}

#[derive(Serialize)]
struct ItemSimulado {
    no: u32,
    pai: Option<u32>,
    pasta: String,
    e_pasta: bool,
    ok: bool,
    ganho: u64,
    checagens: Vec<Checagem>,
}

/// O disco já consultado: a simulação avalia sob a trava da análise sem
/// esperar o disco (num HD frio, consultar centenas de itens levaria segundos).
struct DiscoLido {
    itens: HashMap<String, Result<ida_core::plano::Live, String>>,
    lixeiras: HashMap<char, ida_core::plano::Bin>,
}

impl ida_core::plano::Probe for DiscoLido {
    fn live(&self, path: &str) -> Result<ida_core::plano::Live, String> {
        self.itens
            .get(path)
            .cloned()
            .unwrap_or_else(|| Err("não consultado".into()))
    }
    fn bin(&self, drive: char) -> ida_core::plano::Bin {
        self.lixeiras.get(&drive).cloned().unwrap_or_default()
    }
}

/// Simula o plano: confere cada item no disco agora, sem alterar nada.
#[tauri::command]
async fn plano_simular(app: tauri::AppHandle) -> Result<Vec<ItemSimulado>, String> {
    use ida_core::plano::Probe;
    tauri::async_runtime::spawn_blocking(move || {
        let estado = app.state::<Estado>();
        let dados = app.state::<Dados>();
        let (run, itens) = itens_do_plano(&estado, &dados)?;
        // 1. Caminhos, sob a trava (rápido).
        let caminhos: Vec<String> = estado
            .0
            .lock()
            .map_err(|_| "estado indisponível")?
            .with_index(|idx| {
                itens
                    .iter()
                    .filter(|&&n| (n as usize) < idx.len())
                    .map(|&n| idx.path(n, '\\'))
                    .collect()
            })
            .ok_or("nenhuma análise concluída")?;
        // 2. O disco, sem a trava.
        let disco = ida_core::vivo::Disco;
        let mut lido = DiscoLido {
            itens: HashMap::new(),
            lixeiras: HashMap::new(),
        };
        for c in caminhos {
            if let Some(l) = c.chars().next().filter(|c| c.is_ascii_alphabetic()) {
                let l = l.to_ascii_uppercase();
                lido.lixeiras.entry(l).or_insert_with(|| disco.bin(l));
            }
            let v = disco.live(&c);
            lido.itens.insert(c, v);
        }
        // 3. Os validadores, sob a trava, com o que foi lido.
        let s = estado.0.lock().map_err(|_| "estado indisponível")?;
        if s.progress().run != run {
            return Err("outra análise começou".to_string());
        }
        s.with_view(|idx, v| {
            let resultado = ida_core::plano::simulate(idx, &v.classes, &itens, &lido);
            let aprovados = resultado
                .iter()
                .filter(|r| r.ok)
                .filter_map(|r| {
                    let l = lido.itens.get(&r.path)?.as_ref().ok()?;
                    Some((
                        r.node,
                        r.path.clone(),
                        ida_exec::Expect {
                            dir: l.dir,
                            file_id: l.file_id,
                            size: l.size,
                            modified: l.modified,
                            total: idx.totals(r.node).logical,
                        },
                    ))
                })
                .collect();
            if let Ok(mut g) = dados.simulado.lock() {
                *g = Some(Simulado {
                    run,
                    quando: std::time::Instant::now(),
                    plano: itens.clone(),
                    aprovados,
                });
            }
            resultado
                .into_iter()
                .map(|r| ItemSimulado {
                    no: r.node,
                    pai: idx.parent(r.node),
                    pasta: r.path,
                    e_pasta: r.dir,
                    ok: r.ok,
                    ganho: r.gain,
                    checagens: r
                        .checks
                        .into_iter()
                        .map(|c| Checagem {
                            n: c.check as u8,
                            ok: c.ok,
                            nota: c.note,
                        })
                        .collect(),
                })
                .collect()
        })
        .ok_or_else(|| "nenhuma análise concluída".to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

// ------------------------------------------------------------ Operações (Fase 5)

const AJUSTES_OPERACOES: &str = "operacoes/ajustes.txt";
/// Uma simulação vale por 10 minutos; depois, é preciso simular de novo.
const VALIDADE_SIMULACAO: std::time::Duration = std::time::Duration::from_secs(600);

fn operacoes_permitidas(dados: &Dados) -> bool {
    dados
        .pasta
        .read(std::path::Path::new(AJUSTES_OPERACOES))
        .is_ok_and(|b| {
            String::from_utf8_lossy(&b)
                .lines()
                .any(|l| l.trim() == "executar=sim")
        })
}

/// Executar operações fica desligado até o usuário ligar (ADR 0015).
#[tauri::command]
async fn operacoes_estado(dados: State<'_, Dados>) -> Result<bool, String> {
    Ok(operacoes_permitidas(&dados))
}

#[tauri::command]
async fn operacoes_permitir(dados: State<'_, Dados>, sim: bool) -> Result<bool, String> {
    let texto = format!("executar={}\n", if sim { "sim" } else { "nao" });
    dados
        .pasta
        .write(std::path::Path::new(AJUSTES_OPERACOES), texto.as_bytes())
        .map_err(|e| e.to_string())?;
    Ok(operacoes_permitidas(&dados))
}

#[derive(Serialize)]
struct Executado {
    no: u32,
    pasta: String,
    feito: bool,
    motivo: String,
    bytes: u64,
}

/// Move para a Lixeira os itens aprovados na última simulação. O executor
/// confere cada um de novo; o que mudou fica onde está.
#[tauri::command]
async fn plano_executar(app: tauri::AppHandle) -> Result<Vec<Executado>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let estado = app.state::<Estado>();
        let dados = app.state::<Dados>();
        if !operacoes_permitidas(&dados) {
            return Err("executar operações está desligado nas configurações do plano".to_string());
        }
        let (run, itens) = itens_do_plano(&estado, &dados)?;
        let aprovados = {
            let g = dados.simulado.lock().map_err(|_| "estado indisponível")?;
            let Some(sim) = g.as_ref() else {
                return Err("simule o plano antes de executar".to_string());
            };
            if sim.run != run || sim.plano != itens {
                return Err("o plano mudou depois da simulação: simule de novo".to_string());
            }
            if sim.quando.elapsed() > VALIDADE_SIMULACAO {
                return Err("a simulação tem mais de 10 minutos: simule de novo".to_string());
            }
            sim.aprovados.clone()
        };
        let mut out = Vec::new();
        for (no, pasta, e) in aprovados {
            let r = ida_exec::recycle(&pasta, &e);
            out.push(Executado {
                no,
                feito: r.is_ok(),
                motivo: r.err().map(|x| x.to_string()).unwrap_or_default(),
                bytes: e.total,
                pasta,
            });
        }
        // Os feitos saem do plano; a simulação deixa de valer.
        if let Ok(mut p) = dados.plano.lock() {
            p.1.retain(|n| !out.iter().any(|x| x.feito && x.no == *n));
        }
        if let Ok(mut g) = dados.simulado.lock() {
            *g = None;
        }
        // Histórico na pasta de dados (ADR 0015): uma linha por item.
        let mut h = String::new();
        for x in &out {
            h.push_str(&format!(
                "{}\t{}\t{}\t{}\n",
                if x.feito { "lixeira" } else { "pulado" },
                x.bytes,
                x.pasta.replace(['\t', '\n'], " "),
                x.motivo.replace(['\t', '\n'], " ")
            ));
        }
        if !h.is_empty() {
            gravar_historico(&dados, &h);
        }
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Serialize)]
struct Execucao {
    quando: u64,
    feitos: usize,
    pulados: usize,
    bytes: u64,
}

/// As 20 execuções mais recentes, do histórico na pasta de dados.
#[tauri::command]
async fn operacoes_historico(dados: State<'_, Dados>) -> Result<Vec<Execucao>, String> {
    let pasta = std::path::Path::new("operacoes/historico");
    let mut nomes = dados.pasta.list(pasta).map_err(|e| e.to_string())?;
    nomes.sort_by(|a, b| b.cmp(a));
    Ok(nomes
        .into_iter()
        .filter_map(|n| {
            let quando: u64 = n.strip_suffix(".tsv")?.parse().ok()?;
            let b = dados.pasta.read(&pasta.join(&n)).ok()?;
            let texto = String::from_utf8_lossy(&b);
            let linhas: Vec<&str> = texto.lines().skip(1).collect();
            let feitos: Vec<&&str> = linhas
                .iter()
                .filter(|l| !l.starts_with("pulado\t"))
                .collect();
            Some(Execucao {
                quando,
                feitos: feitos.len(),
                pulados: linhas.len() - feitos.len(),
                bytes: feitos
                    .iter()
                    .filter_map(|l| l.split('\t').nth(1)?.parse::<u64>().ok())
                    .sum(),
            })
        })
        .take(20)
        .collect())
}

/// Uma linha no histórico de operações (pasta de dados).
fn registrar_operacao(dados: &Dados, resultado: &str, bytes: u64, caminho: &str, motivo: &str) {
    let limpo = |t: &str| t.replace(['\t', '\n', '\r'], " ");
    gravar_historico(
        dados,
        &format!(
            "{resultado}\t{bytes}\t{}\t{}\n",
            limpo(caminho),
            limpo(motivo)
        ),
    );
}

/// Acrescenta ao arquivo deste segundo: duas operações seguidas (copiar e
/// mandar a origem para a Lixeira) não podem apagar o registro uma da outra.
fn gravar_historico(dados: &Dados, linhas: &str) {
    let nome = format!("operacoes/historico/{}.tsv", agora());
    let nome = std::path::Path::new(&nome);
    let mut h = dados
        .pasta
        .read(nome)
        .unwrap_or_else(|_| b"resultado\tbytes\tcaminho\tmotivo\n".to_vec());
    h.extend_from_slice(linhas.as_bytes());
    let _ = dados.pasta.write(nome, &h);
}

#[derive(Serialize)]
struct LixeiraUnidade {
    letra: String,
    bytes: u64,
    itens: u64,
}

/// A Lixeira de cada unidade (só leitura).
#[tauri::command]
async fn lixeiras() -> Result<Vec<LixeiraUnidade>, String> {
    tauri::async_runtime::spawn_blocking(|| {
        ('C'..='Z')
            .filter(|&l| ida_core::drives::available(l))
            .filter_map(|l| {
                let (bytes, itens) = ida_exec::recycle_bin(l)?;
                Some(LixeiraUnidade {
                    letra: l.to_string(),
                    bytes,
                    itens,
                })
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())
}

/// Esvazia a Lixeira de uma unidade (a interface confirma antes: não tem volta).
#[tauri::command]
async fn lixeira_esvaziar(app: tauri::AppHandle, unidade: String) -> Result<u64, String> {
    let l = letra(&unidade)?;
    tauri::async_runtime::spawn_blocking(move || {
        let dados = app.state::<Dados>();
        if !operacoes_permitidas(&dados) {
            return Err("executar operações está desligado".to_string());
        }
        let r = ida_exec::empty_recycle_bin(l);
        let onde = format!("{l}:\\$Recycle.Bin");
        match &r {
            Ok(b) => registrar_operacao(&dados, "lixeira-esvaziada", *b, &onde, ""),
            Err(e) => registrar_operacao(&dados, "pulado", 0, &onde, &e.to_string()),
        }
        r.map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn componentes_estado(dados: State<'_, Dados>) -> Result<Componentes, String> {
    let mut c = dados
        .componentes
        .lock()
        .map_err(|_| "estado indisponível")?
        .clone();
    if c.fase.is_empty() {
        c.fase = "parado";
    }
    c.elevado = ida_exec::is_elevated();
    Ok(c)
}

/// Limpeza do repositório de componentes do Windows (DISM), numa thread: leva minutos.
#[tauri::command]
async fn componentes_limpar(app: tauri::AppHandle) -> Result<(), String> {
    let dados = app.state::<Dados>();
    if !operacoes_permitidas(&dados) {
        return Err("executar operações está desligado".into());
    }
    {
        let mut c = dados
            .componentes
            .lock()
            .map_err(|_| "estado indisponível")?;
        if c.fase == "limpando" {
            return Err("a limpeza já está em andamento".into());
        }
        *c = Componentes {
            fase: "limpando",
            ..Default::default()
        };
    }
    let h = app.clone();
    std::thread::spawn(move || {
        let sistema = std::env::var("SystemDrive")
            .ok()
            .and_then(|s| s.chars().next())
            .unwrap_or('C');
        let livre = || ida_core::drives::space(sistema).map(|(_, livre)| livre);
        let antes = livre();
        // Elevado: o executor roda o DISM. Senão: o auxiliar elevado (UAC),
        // que só aceita se o app estiver instalado numa pasta protegida.
        let r: Result<bool, String> = if ida_exec::is_elevated() {
            ida_exec::clean_component_store()
                .map(|o| o.restart)
                .map_err(|e| e.to_string())
        } else {
            ida_core::session::clean_components_via_broker()
        };
        let depois = livre();
        let liberado = antes.zip(depois).map(|(a, d)| d.saturating_sub(a));
        let dados = h.state::<Dados>();
        let winsxs = format!("{sistema}:\\Windows\\WinSxS");
        match &r {
            Ok(_) => registrar_operacao(
                &dados,
                "componentes-limpos",
                liberado.unwrap_or(0),
                &winsxs,
                "",
            ),
            Err(e) => registrar_operacao(&dados, "pulado", 0, &winsxs, e),
        }
        if let Ok(mut c) = dados.componentes.lock() {
            *c = match r {
                Ok(restart) => Componentes {
                    fase: "pronto",
                    liberado,
                    reiniciar: restart,
                    ..Default::default()
                },
                Err(e) => Componentes {
                    fase: "falhou",
                    erro: Some(e),
                    ..Default::default()
                },
            };
        };
    });
    Ok(())
}

// ------------------------------------------------------------ Transferências (Fase 6)

#[derive(Serialize)]
struct DestinoT {
    letra: String,
    livre: u64,
    cabe: bool,
    nota: Option<String>,
    midia: &'static str,
}

#[derive(Serialize)]
struct Transferencia {
    nome: String,
    launcher: &'static str,
    pasta: String,
    no: u32,
    pai: Option<u32>,
    tamanho: u64,
    /// "oficial", "reinstalar", "localizar" ou "copia".
    fluxo: &'static str,
    passos: Vec<&'static str>,
    destinos: Vec<DestinoT>,
}

/// Jogos de 1 GB ou mais da análise atual, com onde caberiam e o caminho
/// oficial do launcher (ADR 0016). Só lê.
#[tauri::command]
async fn transferencias(estado: State<'_, Estado>) -> Result<Vec<Transferencia>, String> {
    use ida_core::transfer::{destinations, flow, Flow};
    let unidades = tauri::async_runtime::spawn_blocking(ida_core::drives::list)
        .await
        .map_err(|e| e.to_string())?;
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let raiz = s
        .root()
        .map(|r| r.to_string_lossy().into_owned())
        .unwrap_or_default();
    let origem = unidade_da_raiz(&raiz).ok_or("as transferências valem para unidades inteiras")?;
    let midia = unidades
        .iter()
        .find(|d| d.letter == origem)
        .map_or(ida_core::drives::Drive::unknown_media(), |d| d.media);
    s.with_view(|idx, v| {
        const GB: u64 = 1_000_000_000;
        let mut itens: Vec<(String, &'static str, u32, Option<ida_identify::games::Launcher>)> = Vec::new();
        for g in &v.identified.games {
            if g.kind != ida_identify::games::Kind::Game {
                continue;
            }
            if let Some(n) = ida_identify::claims::locate(idx, &raiz, &g.location) {
                itens.push((g.name.clone(), g.launcher.name(), n, Some(g.launcher)));
            }
        }
        for g in &v.identified.loose {
            if !itens.iter().any(|x| x.2 == g.node) {
                itens.push((g.name.clone(), "Sem launcher", g.node, None));
            }
        }
        let mut out: Vec<Transferencia> = itens
            .into_iter()
            .filter_map(|(nome, launcher, no, l)| {
                let tamanho = idx.totals(no).allocated;
                if tamanho < GB {
                    return None;
                }
                let (fluxo, passos): (&'static str, Vec<&'static str>) = match l {
                    Some(l) => {
                        let (f, p) = flow(l);
                        (
                            match f {
                                Flow::Official => "oficial",
                                Flow::Reinstall => "reinstalar",
                                Flow::Locate => "localizar",
                            },
                            p.to_vec(),
                        )
                    }
                    None => (
                        "copia",
                        vec![
                            "Jogo sem launcher: se ele tem instalador próprio, desinstale e instale de novo na outra unidade.",
                            "Ou deixe o app copiar para outra unidade e conferir cada arquivo (botão abaixo; a execução precisa estar ligada na tela Plano).",
                        ],
                    ),
                };
                Some(Transferencia {
                    nome,
                    launcher,
                    pasta: idx.path(no, '\\'),
                    no,
                    pai: idx.parent(no),
                    tamanho,
                    fluxo,
                    passos,
                    destinos: destinations(tamanho, origem, midia, &unidades)
                        .into_iter()
                        .map(|d| DestinoT {
                            letra: d.letter.to_string(),
                            livre: d.free,
                            cabe: d.fits,
                            nota: d.note,
                            midia: d.media.name(),
                        })
                        .collect(),
                })
            })
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.tamanho));
        out
    })
    .ok_or_else(|| "nenhuma análise concluída".into())
}

/// Cópia verificada em andamento ou concluída (ADR 0016).
#[derive(Default)]
struct Copia {
    fase: &'static str,
    origem: String,
    destino: String,
    progresso: Arc<ida_exec::CopyProgress>,
    cancelar: Arc<std::sync::atomic::AtomicBool>,
    /// A origem foi para a Lixeira depois da cópia conferida.
    origem_na_lixeira: bool,
    /// Por que a origem ficou, ou por que a cópia falhou.
    motivo: Option<String>,
}

#[derive(Serialize)]
struct EstadoCopia {
    /// "parado", "copiando", "pronto", "falhou".
    fase: &'static str,
    origem: String,
    destino: String,
    total: u64,
    feitos: u64,
    arquivos: u64,
    origem_na_lixeira: bool,
    motivo: Option<String>,
}

/// Copia um jogo para `X:\Jogos\<pasta>` e confere; depois manda a origem
/// para a Lixeira. Só jogos sem launcher e de launchers que localizam uma
/// pasta (GOG, Battle.net, EA): os outros têm caminho oficial.
#[tauri::command]
async fn transferencia_copiar(
    app: tauri::AppHandle,
    no: u32,
    destino: String,
) -> Result<(), String> {
    use ida_core::transfer::{flow, Flow};
    let l = letra(&destino)?;
    let dados = app.state::<Dados>();
    if !operacoes_permitidas(&dados) {
        return Err("executar operações está desligado nas configurações do plano".into());
    }
    let (origem, total) = {
        let s = app.state::<Estado>();
        let s = s.0.lock().map_err(|_| "estado indisponível")?;
        let raiz = s
            .root()
            .map(|r| r.to_string_lossy().into_owned())
            .unwrap_or_default();
        s.with_view(|idx, v| {
            if (no as usize) >= idx.len() {
                return Err("item inexistente".to_string());
            }
            let de_launcher = v
                .identified
                .games
                .iter()
                .find(|g| ida_identify::claims::locate(idx, &raiz, &g.location) == Some(no));
            let pode = match de_launcher {
                Some(g) => flow(g.launcher).0 == Flow::Locate,
                None => v.identified.loose.iter().any(|g| g.node == no),
            };
            if !pode {
                return Err("este jogo tem caminho oficial pelo launcher: use-o".to_string());
            }
            Ok((idx.path(no, '\\'), idx.totals(no).logical))
        })
        .ok_or("nenhuma análise concluída")??
    };
    let nome = origem.rsplit('\\').next().unwrap_or("jogo").to_owned();
    let dest = format!("{l}:\\Jogos\\{nome}");
    let expect = ida_exec::identity(&origem, total).map_err(|e| e.to_string())?;
    let (progresso, cancelar) = {
        let mut c = dados.copia.lock().map_err(|_| "estado indisponível")?;
        if c.fase == "copiando" {
            return Err("já há uma cópia em andamento".into());
        }
        *c = Copia {
            fase: "copiando",
            origem: origem.clone(),
            destino: dest.clone(),
            ..Default::default()
        };
        (c.progresso.clone(), c.cancelar.clone())
    };
    let h = app.clone();
    std::thread::spawn(move || {
        let r = ida_exec::copy_verified(&origem, &dest, &expect, &cancelar, &progresso);
        let dados = h.state::<Dados>();
        let (fase, na_lixeira, motivo) = match r {
            Ok(c) => {
                registrar_operacao(
                    &dados,
                    "copiado-conferido",
                    c.bytes,
                    &dest,
                    &format!("de {origem}"),
                );
                match ida_exec::recycle(&origem, &expect) {
                    Ok(()) => {
                        registrar_operacao(
                            &dados,
                            "lixeira",
                            c.bytes,
                            &origem,
                            "origem depois da cópia conferida",
                        );
                        ("pronto", true, None)
                    }
                    Err(e) => ("pronto", false, Some(e.to_string())),
                }
            }
            Err(e) => {
                registrar_operacao(&dados, "pulado", 0, &origem, &format!("cópia: {e}"));
                ("falhou", false, Some(e.to_string()))
            }
        };
        if let Ok(mut c) = dados.copia.lock() {
            c.fase = fase;
            c.origem_na_lixeira = na_lixeira;
            c.motivo = motivo;
        };
    });
    Ok(())
}

#[tauri::command]
async fn transferencia_estado(dados: State<'_, Dados>) -> Result<EstadoCopia, String> {
    use std::sync::atomic::Ordering::Relaxed;
    let c = dados.copia.lock().map_err(|_| "estado indisponível")?;
    Ok(EstadoCopia {
        fase: if c.fase.is_empty() { "parado" } else { c.fase },
        origem: c.origem.clone(),
        destino: c.destino.clone(),
        total: c.progresso.total.load(Relaxed),
        feitos: c.progresso.done.load(Relaxed),
        arquivos: c.progresso.files.load(Relaxed),
        origem_na_lixeira: c.origem_na_lixeira,
        motivo: c.motivo.clone(),
    })
}

#[tauri::command]
async fn transferencia_cancelar(dados: State<'_, Dados>) -> Result<(), String> {
    let c = dados.copia.lock().map_err(|_| "estado indisponível")?;
    c.cancelar.store(true, std::sync::atomic::Ordering::Relaxed);
    Ok(())
}

#[derive(Serialize)]
struct PastaConhecida {
    nome: &'static str,
    caminho: String,
    /// Medido na análise atual, se a pasta está nela.
    tamanho: Option<u64>,
    no: Option<u32>,
    pai: Option<u32>,
    passos: Vec<&'static str>,
    destinos: Vec<DestinoT>,
}

/// Documentos, Downloads, Vídeos e as outras pastas que o Windows muda de
/// unidade pela aba "Local" (ADR 0016: o dono move). Só lê.
#[tauri::command]
async fn pastas_conhecidas(estado: State<'_, Estado>) -> Result<Vec<PastaConhecida>, String> {
    use ida_core::transfer::{destinations, known_folders, KNOWN_FOLDER_STEPS};
    let (pastas, unidades) =
        tauri::async_runtime::spawn_blocking(|| (known_folders(), ida_core::drives::list()))
            .await
            .map_err(|e| e.to_string())?;
    let s = estado.0.lock().map_err(|_| "estado indisponível")?;
    let raiz = s
        .root()
        .map(|r| r.to_string_lossy().into_owned())
        .unwrap_or_default();
    Ok(pastas
        .into_iter()
        .map(|(nome, caminho)| {
            let no = s
                .with_index(|idx| {
                    ida_identify::claims::locate(idx, &raiz, std::path::Path::new(&caminho))
                })
                .flatten();
            let (tamanho, pai) = no
                .and_then(|n| s.with_index(|idx| (idx.totals(n).allocated, idx.parent(n))))
                .map_or((None, None), |(t, p)| (Some(t), p));
            let origem = caminho.chars().next().unwrap_or('C').to_ascii_uppercase();
            let midia = unidades
                .iter()
                .find(|d| d.letter == origem)
                .map_or(ida_core::drives::Drive::unknown_media(), |d| d.media);
            PastaConhecida {
                nome,
                destinos: destinations(tamanho.unwrap_or(0), origem, midia, &unidades)
                    .into_iter()
                    .map(|d| DestinoT {
                        letra: d.letter.to_string(),
                        livre: d.free,
                        cabe: d.fits,
                        nota: d.note,
                        midia: d.media.name(),
                    })
                    .collect(),
                caminho,
                tamanho,
                no,
                pai,
                passos: KNOWN_FOLDER_STEPS.to_vec(),
            }
        })
        .collect())
}

#[derive(Serialize)]
struct Sobre {
    versao: &'static str,
    pasta_programa: String,
    pasta_dados: String,
    administrador: bool,
}

/// Versão e onde o programa vive (ADR 0004 e 0017).
#[tauri::command]
async fn sobre(dados: State<'_, Dados>) -> Result<Sobre, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    Ok(Sobre {
        versao: env!("CARGO_PKG_VERSION"),
        pasta_programa: exe
            .parent()
            .map(|p| p.display().to_string())
            .unwrap_or_default(),
        pasta_dados: dados.pasta.root().display().to_string(),
        administrador: ida_exec::is_elevated(),
    })
}

// ------------------------------------------------------------ Atualização do programa (ADR 0017)

#[derive(Serialize)]
struct Atualizacao {
    /// Versão mais nova anunciada, se houver.
    versao: Option<String>,
    notas: String,
    tamanho: u64,
    procurar: bool,
    ultima: u64,
    erro: Option<String>,
    /// Instalado pelo instalador (só assim dá para atualizar por aqui).
    instalado: bool,
}

fn versao_atual() -> ida_rules::release::Version {
    // Um teste do ida-rules garante que a versão do programa é legível.
    ida_rules::release::Version::parse(env!("CARGO_PKG_VERSION")).expect("versão do programa")
}

fn estado_atualizacao(dados: &Dados) -> Atualizacao {
    let a = atualizacao::load_settings(&dados.pasta);
    let nova = atualizacao::pending(
        &dados.pasta,
        &ida_rules::release::PUBLIC_KEY,
        versao_atual(),
    );
    Atualizacao {
        versao: nova.as_ref().map(|r| r.version.to_string()),
        tamanho: nova.as_ref().map_or(0, |r| r.size),
        notas: nova.map(|r| r.notes).unwrap_or_default(),
        procurar: a.check,
        ultima: a.last_check,
        erro: a.last_error,
        instalado: std::env::current_exe()
            .is_ok_and(|e| e.with_file_name("uninstall.exe").is_file()),
    }
}

fn procurar_atualizacao(dados: &Dados) -> Atualizacao {
    let r = atualizacao::check(
        &dados.pasta,
        &ida_rules::release::PUBLIC_KEY,
        versao_atual(),
        atualizacao::ANNOUNCE_URL,
        ida_core::rede::get,
    );
    // Lido de novo: o usuário pode ter desligado a busca durante o pedido.
    let mut a = atualizacao::load_settings(&dados.pasta);
    a.last_check = agora();
    a.last_error = r.err();
    let _ = atualizacao::save_settings(&dados.pasta, &a);
    estado_atualizacao(dados)
}

#[tauri::command]
async fn atualizacao_estado(dados: State<'_, Dados>) -> Result<Atualizacao, String> {
    Ok(estado_atualizacao(&dados))
}

#[tauri::command]
async fn atualizacao_ajustar(
    dados: State<'_, Dados>,
    procurar: bool,
) -> Result<Atualizacao, String> {
    let mut a = atualizacao::load_settings(&dados.pasta);
    a.check = procurar;
    atualizacao::save_settings(&dados.pasta, &a)?;
    Ok(estado_atualizacao(&dados))
}

#[tauri::command]
async fn atualizacao_procurar(app: tauri::AppHandle) -> Result<Atualizacao, String> {
    tauri::async_runtime::spawn_blocking(move || procurar_atualizacao(&app.state::<Dados>()))
        .await
        .map_err(|e| e.to_string())
}

/// Baixa, confere e inicia o instalador; se ele iniciou, o programa fecha.
#[tauri::command]
async fn atualizacao_instalar(app: tauri::AppHandle) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dados = app.state::<Dados>();
        if !estado_atualizacao(&dados).instalado {
            return Err("esta cópia não veio do instalador: instale a versão nova por ele".into());
        }
        let copiando = dados.copia.lock().is_ok_and(|c| c.fase == "copiando");
        let limpando = dados.componentes.lock().is_ok_and(|c| c.fase == "limpando");
        if copiando || limpando {
            return Err("espere a cópia ou a limpeza em andamento terminar".into());
        }
        let nova = atualizacao::pending(
            &dados.pasta,
            &ida_rules::release::PUBLIC_KEY,
            versao_atual(),
        )
        .ok_or("nenhuma versão nova")?;
        let exe = atualizacao::download(
            &dados.pasta,
            &nova,
            atualizacao::ANNOUNCE_URL,
            ida_core::rede::get,
        )?;
        ida_exec::start_installer(&exe.to_string_lossy(), &nova.sha256)
            .map_err(|e| e.to_string())?;
        app.exit(0);
        Ok(())
    })
    .await
    .map_err(|e| e.to_string())?
}

// ------------------------------------------------------------ Regras (ADR 0005)

fn agora() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

#[derive(Serialize)]
struct PacoteInfo {
    versao: u32,
    nome: String,
    data: String,
    regras: usize,
}

impl From<&ida_rules::Pack> for PacoteInfo {
    fn from(p: &ida_rules::Pack) -> Self {
        PacoteInfo {
            versao: p.version,
            nome: p.name.clone(),
            data: p.date.clone(),
            regras: p.rules.len(),
        }
    }
}

#[derive(Serialize)]
struct Guardada {
    versao: u32,
    pacote: Option<PacoteInfo>,
    /// Por que não vale (assinatura não confere, arquivo ausente...).
    problema: Option<String>,
}

#[derive(Serialize)]
struct RegrasEstado {
    ativa: PacoteInfo,
    /// "embutido" ou "baixado".
    origem: &'static str,
    embutida: PacoteInfo,
    guardadas: Vec<Guardada>,
    atualizar: bool,
    fixar: Option<u32>,
    /// Última busca (segundos desde 1970; 0: nunca).
    ultima: u64,
    erro: Option<String>,
    procurando: bool,
}

/// Confere as versões guardadas, escolhe a que vale e passa a usá-la nas
/// próximas classificações.
fn aplicar_regras(dados: &Dados) -> Result<RegrasEstado, String> {
    let r = dados.regras.lock().map_err(|_| "estado indisponível")?;
    let guardadas = pacotes::stored(&dados.pasta, &ida_rules::sign::PUBLIC_KEY);
    let embutida = ida_rules::embedded();
    let (ativa, origem) = pacotes::choose(&embutida, &guardadas, r.ajustes.pinned);
    ida_rules::set_active(Arc::clone(&ativa));
    Ok(RegrasEstado {
        ativa: PacoteInfo::from(&*ativa),
        origem: match origem {
            Origin::Embedded => "embutido",
            Origin::Downloaded => "baixado",
        },
        embutida: PacoteInfo::from(&*embutida),
        guardadas: guardadas
            .iter()
            .map(|g| Guardada {
                versao: g.version,
                pacote: g.pack.as_ref().ok().map(|p| PacoteInfo::from(&**p)),
                problema: g.pack.as_ref().err().cloned(),
            })
            .collect(),
        atualizar: r.ajustes.update,
        fixar: r.ajustes.pinned,
        ultima: r.ajustes.last_check,
        erro: r.ajustes.last_error.clone(),
        procurando: r.procurando,
    })
}

/// Busca uma versão nova agora (bloqueia: rode fora da janela).
fn procurar_regras(dados: &Dados) -> Result<RegrasEstado, String> {
    {
        let mut r = dados.regras.lock().map_err(|_| "estado indisponível")?;
        if r.procurando {
            drop(r);
            return aplicar_regras(dados);
        }
        r.procurando = true;
    }
    let res = pacotes::check(
        &dados.pasta,
        &ida_rules::sign::PUBLIC_KEY,
        pacotes::MANIFEST_URL,
        ida_core::rede::get,
    );
    {
        let mut r = dados.regras.lock().map_err(|_| "estado indisponível")?;
        r.procurando = false;
        r.ajustes.last_check = agora();
        r.ajustes.last_error = res.as_ref().err().cloned();
        let _ = pacotes::save_settings(&dados.pasta, &r.ajustes);
    }
    // Uma versão nova vale para as próximas análises.
    aplicar_regras(dados)
}

#[tauri::command]
async fn regras_estado(dados: State<'_, Dados>) -> Result<RegrasEstado, String> {
    aplicar_regras(&dados)
}

#[tauri::command]
async fn regras_ajustar(
    dados: State<'_, Dados>,
    atualizar: bool,
    fixar: Option<u32>,
) -> Result<RegrasEstado, String> {
    {
        let mut r = dados.regras.lock().map_err(|_| "estado indisponível")?;
        if let Some(v) = fixar {
            let conhecida = v == ida_rules::embedded().version
                || pacotes::stored(&dados.pasta, &ida_rules::sign::PUBLIC_KEY)
                    .iter()
                    .any(|g| g.version == v && g.pack.is_ok());
            if !conhecida {
                return Err("versão de regras desconhecida".into());
            }
        }
        r.ajustes.update = atualizar;
        r.ajustes.pinned = fixar;
        pacotes::save_settings(&dados.pasta, &r.ajustes)?;
    }
    aplicar_regras(&dados)
}

#[tauri::command]
async fn regras_procurar(app: tauri::AppHandle) -> Result<RegrasEstado, String> {
    tauri::async_runtime::spawn_blocking(move || procurar_regras(&app.state::<Dados>()))
        .await
        .map_err(|e| e.to_string())?
}

/// Aviso do próprio Windows, para quando ainda não há janela onde mostrar.
fn avisar(texto: &str) {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK};
        let w = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (t, titulo) = (w(texto), w("Intelligent Disk Analyzer"));
        // SAFETY: textos terminados em zero, vivos durante a chamada.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                t.as_ptr(),
                titulo.as_ptr(),
                MB_OK | MB_ICONERROR,
            )
        };
    }
    #[cfg(not(windows))]
    eprintln!("{texto}");
}

fn main() {
    tauri::Builder::default()
        .manage(Estado(Mutex::new(Session::new())))
        .invoke_handler(tauri::generate_handler![
            listar_unidades,
            analise_rapida,
            ultima_analise,
            abrir_ultima,
            iniciar_analise,
            progresso,
            cancelar,
            filhos,
            posicao,
            buscar,
            arvore,
            arvore_linhas,
            arvore_abrir,
            trilha,
            treemap,
            historico,
            anotar,
            porque,
            jogos,
            resumo,
            aplicativos,
            mudancas,
            alertas,
            duplicados_iniciar,
            duplicados_estado,
            duplicados_cancelar,
            ultimo_download,
            plano_alternar,
            plano_itens,
            plano_limpar,
            plano_simular,
            plano_executar,
            operacoes_estado,
            operacoes_permitir,
            operacoes_historico,
            lixeiras,
            lixeira_esvaziar,
            componentes_estado,
            componentes_limpar,
            transferencias,
            transferencia_copiar,
            transferencia_estado,
            transferencia_cancelar,
            pastas_conhecidas,
            sobre,
            atualizacao_estado,
            atualizacao_ajustar,
            atualizacao_procurar,
            atualizacao_instalar,
            regras_estado,
            regras_ajustar,
            regras_procurar
        ])
        .setup(|app| {
            // Pasta de dados ao lado do executável, uma por conta do Windows
            // (ADR 0004); o WebView2 grava nela, não em %LocalAppData%.
            let exe = std::env::current_exe()?;
            let programa = exe.parent().ok_or("executável sem pasta")?;
            let base = programa.join("contas");
            let dados = match DataDir::open_for_account(&base) {
                Ok(d) => d,
                Err(e) => {
                    avisar(&format!(
                        "O programa não conseguiu abrir a pasta de dados desta conta do Windows.\n\n{}\n{e}\n\nInstalar de novo pelo instalador costuma resolver; os dados ficam.",
                        base.display()
                    ));
                    std::process::exit(1);
                }
            };
            // Dados da 0.1.0-beta.1, que ficavam em `data\`. Elevado, o programa
            // poderia pegar os de outra conta: espera a próxima abertura normal.
            if !ida_exec::is_elevated() {
                let _ = ida_store::migrate(&programa.join("data"), &dados);
            }
            let webview = dados.root().join("webview");
            let ajustes = pacotes::load_settings(&dados);
            app.manage(Dados {
                pasta: dados,
                registrada: Mutex::new(0),
                notas: Mutex::new(Notas::default()),
                regras: Mutex::new(Regras {
                    ajustes,
                    procurando: false,
                }),
                concluida_em: Mutex::new((0, 0)),
                mudancas: Mutex::new(None),
                duplicados: Mutex::new(Duplicados::default()),
                download: Mutex::new((0, false, String::new())),
                plano: Mutex::new((0, Vec::new())),
                simulado: Mutex::new(None),
                componentes: Mutex::new(Componentes::default()),
                copia: Mutex::new(Copia::default()),
            });
            let _ = aplicar_regras(&app.state::<Dados>());
            // Uma busca por dia, se ligada, sem atrasar a abertura.
            let h = app.handle().clone();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_secs(5));
                let dados = h.state::<Dados>();
                let devida = dados.regras.lock().is_ok_and(|r| {
                    r.ajustes.update
                        && agora().saturating_sub(r.ajustes.last_check) >= pacotes::INTERVAL_SECS
                });
                if devida {
                    let _ = procurar_regras(&dados);
                }
                let a = atualizacao::load_settings(&dados.pasta);
                if a.check && agora().saturating_sub(a.last_check) >= atualizacao::INTERVAL_SECS {
                    procurar_atualizacao(&dados);
                }
            });
            WebviewWindowBuilder::new(app, "principal", WebviewUrl::default())
                .title("Intelligent Disk Analyzer")
                .inner_size(1280.0, 820.0)
                .min_inner_size(900.0, 600.0)
                .data_directory(webview)
                // ADR 0014: o relatório é um download da própria página (blob:),
                // salvo pelo WebView2 em Downloads. Nenhum outro download é aceito.
                .on_download(|wv, ev| match ev {
                    tauri::webview::DownloadEvent::Requested { url, .. } => url.scheme() == "blob",
                    tauri::webview::DownloadEvent::Finished { path, success, .. } => {
                        let nome = path
                            .as_deref()
                            .and_then(|p| p.file_name())
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        if let Ok(mut d) = wv.state::<Dados>().download.lock() {
                            *d = (d.0 + 1, success, nome);
                        }
                        true
                    }
                    _ => true,
                })
                .build()?;
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("falha ao iniciar a janela");
}
