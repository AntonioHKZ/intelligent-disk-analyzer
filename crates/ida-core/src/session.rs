//! Sessão de análise: uma varredura por vez, numa thread do núcleo, com
//! progresso e cancelamento consultados pela interface.

use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use ida_index::Index;
use ida_scan::{scan, Backend, ScanControl, ScanOptions};

use ida_classify::Classification;

use crate::tree::Tree;
use crate::view::Cache;

/// Estado de navegação ligado ao índice atual: some com uma nova análise.
#[derive(Default)]
pub struct ViewState {
    pub cache: Cache,
    pub tree: Option<Tree>,
    /// Classificação do índice (ADR 0013), calculada ao fim da análise.
    pub classes: Classification,
    /// Quanto a classificação levou.
    pub classify_time: Duration,
    /// O que os provedores acharam (sem as confirmações do usuário).
    pub identified: Identified,
    /// Calculados na primeira vez que alguém pede; somem quando a
    /// classificação muda (ver [`ViewState::set_classes`]).
    categories: Option<Vec<ida_classify::Category>>,
    breakdown: Option<ida_classify::Breakdown>,
}

impl ViewState {
    /// Troca a classificação e descarta o que foi calculado a partir dela.
    pub fn set_classes(&mut self, c: Classification) {
        self.classes = c;
        self.categories = None;
        self.breakdown = None;
    }

    /// Categoria de cada item (para filtrar a busca).
    pub fn categories(&mut self, idx: &Index) -> &[ida_classify::Category] {
        let classes = &self.classes;
        self.categories
            .get_or_insert_with(|| classes.categories(idx))
    }

    /// Espaço por categoria e os maiores blocos.
    pub fn breakdown(&mut self, idx: &Index) -> &ida_classify::Breakdown {
        let classes = &self.classes;
        self.breakdown.get_or_insert_with(|| classes.breakdown(idx))
    }
}

/// Resultado dos provedores para o índice atual.
#[derive(Clone, Debug, Default)]
pub struct Identified {
    /// Alegações-base: proteções, launchers, programas, heurísticas.
    pub base: Vec<ida_classify::Claim>,
    /// Jogos sem launcher (motor e Game Bar) dentro da raiz.
    pub loose: Vec<ida_identify::claims::LooseGame>,
    /// Saves ligados aos jogos.
    pub saves: Vec<ida_identify::saves::Save>,
    /// Pastas de mods (pasta do jogo, AppData, gerenciadores na raiz).
    pub mods: Vec<ida_identify::mods::ModFolder>,
    /// Jogos dos launchers (com o tamanho que cada launcher declara).
    pub games: Vec<ida_identify::games::Game>,
    /// O que se sabe da raiz (unidade do Windows, usuário atual).
    pub context: ida_classify::builtin::Context,
}

/// Identifica e classifica o índice da raiz `root`: proteções embutidas,
/// launchers, programas, jogos sem launcher e saves. Fora do Windows, nada.
pub fn classify_index(idx: &Index, root: &std::path::Path) -> (Classification, Identified) {
    #[cfg(windows)]
    let ident = {
        let o = ida_identify::claims::all(&ida_identify::System, idx, &root.to_string_lossy());
        Identified {
            base: o.claims,
            loose: o.loose,
            saves: o.saves,
            mods: o.mods,
            games: o.found.games,
            context: o.ctx,
        }
    };
    #[cfg(not(windows))]
    let ident = {
        let _ = root;
        Identified::default()
    };
    (ida_classify::classify(idx, ident.base.clone()), ident)
}

/// Estado visível pela interface.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Scanning,
    Done,
    Cancelled,
    Failed(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Progress {
    /// Número da análise nesta sessão (1, 2...); 0 antes da primeira.
    pub run: u64,
    /// Quando o índice aberto foi salvo (segundos Unix), se veio de snapshot.
    pub saved_at: Option<u64>,
    pub phase: Phase,
    pub root: Option<String>,
    pub entries: u64,
    pub bytes: u64,
    pub elapsed: Duration,
}

/// Como ler a unidade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Method {
    /// API do Windows, sem privilégios (padrão).
    Standard,
    /// Tabela de arquivos do NTFS (MFT): bem mais rápida, precisa de
    /// administrador. Direto, se o app já estiver elevado; senão, pelo
    /// `ida-broker` com o UAC (ADR 0011).
    Fast,
}

#[derive(Debug, PartialEq, Eq)]
pub enum StartError {
    /// Já há uma análise em andamento.
    Busy,
    /// A unidade ou pasta não pode ser analisada.
    UnknownDrive,
}

struct Shared {
    run: u64,
    phase: Phase,
    root: Option<PathBuf>,
    started: Option<Instant>,
    finished: Option<Duration>,
    index: Option<Index>,
    /// Quando o índice aberto foi salvo (só para índices abertos de snapshot).
    saved_at: Option<u64>,
    /// Como a última análise foi feita (`win-api`, `mft`, `mft-broker`...).
    method: &'static str,
    /// Ordenação de filhos e árvore do índice atual.
    view: ViewState,
}

pub struct Session {
    shared: Arc<Mutex<Shared>>,
    ctl: Arc<ScanControl>,
    worker: Option<JoinHandle<()>>,
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    pub fn new() -> Self {
        Session {
            shared: Arc::new(Mutex::new(Shared {
                run: 0,
                phase: Phase::Idle,
                root: None,
                started: None,
                finished: None,
                index: None,
                saved_at: None,
                method: "",
                view: ViewState::default(),
            })),
            ctl: Arc::new(ScanControl::default()),
            worker: None,
        }
    }

    /// Analisa a unidade `letter`, que precisa estar em `drives::list()`.
    pub fn start(&mut self, letter: char) -> Result<(), StartError> {
        self.start_with(letter, Method::Standard)
    }

    pub fn start_with(&mut self, letter: char, method: Method) -> Result<(), StartError> {
        let letter = letter.to_ascii_uppercase();
        if !crate::drives::available(letter) {
            return Err(StartError::UnknownDrive);
        }
        self.start_root(PathBuf::from(format!("{letter}:\\")), method)
    }

    /// Analisa uma pasta local: caminho absoluto de uma pasta que existe
    /// (nada de compartilhamentos de rede).
    pub fn start_folder(&mut self, folder: &std::path::Path) -> Result<(), StartError> {
        let s = folder.to_string_lossy();
        let local = folder.is_absolute() && !s.starts_with(r"\\") && !s.starts_with("//");
        if !local || !folder.is_dir() {
            return Err(StartError::UnknownDrive);
        }
        self.start_root(folder.to_path_buf(), Method::Standard)
    }

    /// Abre um índice salvo (snapshot) da raiz `root`, gravado em `saved_at`
    /// (segundos Unix): instantâneo, mas pode estar desatualizado.
    pub fn open_snapshot(
        &mut self,
        root: PathBuf,
        index: Index,
        saved_at: u64,
    ) -> Result<(), StartError> {
        self.start_source(root, Source::Loaded(index, saved_at))
    }

    fn start_root(&mut self, root: PathBuf, method: Method) -> Result<(), StartError> {
        self.start_source(root, Source::Scan(method))
    }

    fn start_source(&mut self, root: PathBuf, source: Source) -> Result<(), StartError> {
        if self.phase() == Phase::Scanning {
            return Err(StartError::Busy);
        }
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
        self.ctl = Arc::new(ScanControl::default());
        {
            let mut s = self.shared.lock().unwrap();
            s.run += 1;
            s.phase = Phase::Scanning;
            s.root = Some(root.clone());
            s.started = Some(Instant::now());
            s.finished = None;
            s.index = None; // o índice anterior é liberado antes da nova análise
            s.method = "";
            s.saved_at = match &source {
                Source::Loaded(_, t) => Some(*t),
                Source::Scan(_) => None,
            };
            s.view = ViewState::default();
        }
        let shared = Arc::clone(&self.shared);
        let ctl = Arc::clone(&self.ctl);
        self.worker = Some(std::thread::spawn(move || {
            let r = match source {
                Source::Scan(Method::Standard) => standard(&root, &ctl),
                Source::Scan(Method::Fast) => fast(&root, &ctl),
                Source::Loaded(index, _) => {
                    ctl.entries
                        .store(index.len() as u64, std::sync::atomic::Ordering::Relaxed);
                    ctl.bytes.store(
                        index.totals(Index::ROOT).allocated,
                        std::sync::atomic::Ordering::Relaxed,
                    );
                    Ok((index, "snapshot"))
                }
            };
            // Classificação fora do lock: a interface continua respondendo.
            let classes = r.as_ref().ok().map(|(index, _)| {
                let t = Instant::now();
                let (c, ident) = classify_index(index, &root);
                (c, ident, t.elapsed())
            });
            let mut s = shared.lock().unwrap();
            if let Some((c, ident, t)) = classes {
                s.view.set_classes(c);
                s.view.identified = ident;
                s.view.classify_time = t;
            }
            s.finished = s.started.map(|t| t.elapsed());
            match r {
                Ok(_) if ctl.is_cancelled() => s.phase = Phase::Cancelled,
                Ok((index, how)) => {
                    s.index = Some(index);
                    s.method = how;
                    s.phase = Phase::Done;
                }
                Err(Stop::Cancelled) => s.phase = Phase::Cancelled,
                Err(Stop::Failed(e)) => s.phase = Phase::Failed(e),
            }
        }));
        Ok(())
    }

    fn phase(&self) -> Phase {
        self.shared.lock().unwrap().phase.clone()
    }

    pub fn progress(&self) -> Progress {
        let s = self.shared.lock().unwrap();
        Progress {
            run: s.run,
            saved_at: s.saved_at,
            phase: s.phase.clone(),
            root: s.root.as_deref().map(|p| p.to_string_lossy().into_owned()),
            entries: self.ctl.entries.load(Ordering::Relaxed),
            bytes: self.ctl.bytes.load(Ordering::Relaxed),
            elapsed: s
                .finished
                .or_else(|| s.started.map(|t| t.elapsed()))
                .unwrap_or_default(),
        }
    }

    pub fn cancel(&self) {
        self.ctl.cancel();
    }

    /// Executa `f` com o índice da última análise concluída.
    pub fn with_index<R>(&self, f: impl FnOnce(&Index) -> R) -> Option<R> {
        let s = self.shared.lock().unwrap();
        s.index.as_ref().map(f)
    }

    /// Como `with_index`, com o estado de navegação desse índice.
    pub fn with_view<R>(&self, f: impl FnOnce(&Index, &mut ViewState) -> R) -> Option<R> {
        let mut g = self.shared.lock().unwrap();
        let s = &mut *g;
        s.index.as_ref().map(|i| f(i, &mut s.view))
    }

    /// Como a última análise concluída foi feita (vazio se nenhuma).
    pub fn method(&self) -> &'static str {
        self.shared.lock().unwrap().method
    }

    /// Reclassifica com as confirmações do usuário ("é jogo" / "não é").
    pub fn apply_user_marks(&self, marks: &[(ida_index::NodeId, bool)]) {
        let mut g = self.shared.lock().unwrap();
        let s = &mut *g;
        if let Some(idx) = s.index.as_ref() {
            let claims = ida_identify::claims::with_user_marks(idx, &s.view.identified.base, marks);
            s.view.set_classes(ida_classify::classify(idx, claims));
        }
    }

    /// Raiz da última análise.
    pub fn root(&self) -> Option<PathBuf> {
        self.shared.lock().unwrap().root.clone()
    }

    /// Espera a análise atual terminar (testes e encerramento).
    pub fn wait(&mut self) {
        if let Some(w) = self.worker.take() {
            let _ = w.join();
        }
    }
}

/// Se a análise rápida pode ser usada agora, e como.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FastAvailability {
    /// O app já está como administrador: lê a MFT direto.
    Elevated,
    /// Pelo `ida-broker`, com o pedido do UAC.
    ViaBroker,
    /// Indisponível, com o motivo para mostrar ao usuário.
    Unavailable(String),
}

#[cfg(windows)]
pub fn fast_availability() -> FastAvailability {
    if ida_broker::session::is_elevated() {
        return FastAvailability::Elevated;
    }
    let Ok(exe) = std::env::current_exe().map(|e| e.with_file_name("ida-broker.exe")) else {
        return FastAvailability::Unavailable("pasta do app desconhecida".into());
    };
    if !exe.is_file() {
        return FastAvailability::Unavailable(
            "o auxiliar ida-broker.exe não está ao lado do app".into(),
        );
    }
    match ida_broker::trust::check_executable(&exe) {
        Ok(_) => FastAvailability::ViaBroker,
        Err(_) => FastAvailability::Unavailable(
            "abra o app como administrador, ou instale-o pelo instalador: \
             assim ele mesmo pede a permissão quando precisa"
                .into(),
        ),
    }
}

#[cfg(not(windows))]
pub fn fast_availability() -> FastAvailability {
    FastAvailability::Unavailable("só no Windows".into())
}

/// De onde vem o índice de uma sessão.
enum Source {
    Scan(Method),
    Loaded(Index, u64),
}

enum Stop {
    Cancelled,
    Failed(String),
}

fn standard(root: &std::path::Path, ctl: &ScanControl) -> Result<(Index, &'static str), Stop> {
    // win-api no Windows; nos outros sistemas, o backend portátil (testes).
    let (backend, how) = if cfg!(windows) {
        (Backend::WinApi, "win-api")
    } else {
        (Backend::Portable, "portatil")
    };
    match scan(root, backend, &ScanOptions::default(), ctl) {
        Ok(o) if o.cancelled => Err(Stop::Cancelled),
        Ok(o) => Ok((o.index, how)),
        Err(e) => Err(Stop::Failed(e.to_string())),
    }
}

#[cfg(windows)]
fn fast(root: &std::path::Path, ctl: &ScanControl) -> Result<(Index, &'static str), Stop> {
    use ida_broker::session::{is_elevated, BrokerError, Session as Broker};
    use std::sync::atomic::Ordering;
    if is_elevated() {
        return match scan(root, Backend::Mft, &ScanOptions::default(), ctl) {
            Ok(o) if o.cancelled => Err(Stop::Cancelled),
            Ok(o) => Ok((o.index, "mft")),
            Err(e) => Err(Stop::Failed(e.to_string())),
        };
    }
    let letter = root
        .to_str()
        .and_then(|s| s.chars().next())
        .ok_or_else(|| Stop::Failed("unidade inválida".into()))?;
    let exe = std::env::current_exe()
        .map_err(|e| Stop::Failed(e.to_string()))?
        .with_file_name("ida-broker.exe");
    if !exe.is_file() {
        return Err(Stop::Failed(
            "o auxiliar ida-broker.exe não está ao lado do app".into(),
        ));
    }
    let explain = |e: BrokerError| match e {
        BrokerError::Untrusted(_) => Stop::Failed(
            "a análise rápida precisa do app instalado numa pasta que só \
             administradores alteram (como Arquivos de Programas), ou do app \
             aberto como administrador"
                .into(),
        ),
        BrokerError::Refused(m) if m.contains("autorizou") => {
            Stop::Failed("o acesso de administrador não foi autorizado".into())
        }
        e => Stop::Failed(e.to_string()),
    };
    let mut b = Broker::start_elevated(&exe).map_err(explain)?;
    if ctl.is_cancelled() {
        return Err(Stop::Cancelled);
    }
    let r = b.read_mft(letter).map_err(explain)?;
    b.close();
    ctl.entries.store(r.index.len() as u64, Ordering::Relaxed);
    ctl.bytes
        .store(r.index.totals(Index::ROOT).allocated, Ordering::Relaxed);
    Ok((r.index, "mft-broker"))
}

/// Limpeza do repositório de componentes pelo auxiliar elevado (ADR 0015 e
/// 0017), para quem não abriu o app como administrador. O auxiliar só é
/// elevado se o executável estiver numa pasta que só administradores alteram
/// (`trust::check_executable`). Devolve se o Windows pede reiniciar.
#[cfg(windows)]
pub fn clean_components_via_broker() -> Result<bool, String> {
    use ida_broker::session::{BrokerError, Session as Broker};
    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .with_file_name("ida-broker.exe");
    if !exe.is_file() {
        return Err("o auxiliar ida-broker.exe não está ao lado do app".into());
    }
    let explain = |e: BrokerError| match e {
        BrokerError::Untrusted(_) => {
            "a limpeza precisa do app instalado numa pasta que só administradores \
             alteram (pelo instalador), ou do app aberto como administrador"
                .to_string()
        }
        BrokerError::Refused(m) if m.contains("autorizou") => {
            "o acesso de administrador não foi autorizado".to_string()
        }
        e => e.to_string(),
    };
    let mut b = Broker::start_elevated(&exe).map_err(explain)?;
    let r = b.clean_components().map_err(explain);
    b.close();
    r
}

#[cfg(not(windows))]
pub fn clean_components_via_broker() -> Result<bool, String> {
    Err("só no Windows".into())
}

#[cfg(not(windows))]
fn fast(_root: &std::path::Path, _ctl: &ScanControl) -> Result<(Index, &'static str), Stop> {
    Err(Stop::Failed("a análise rápida só existe no Windows".into()))
}

impl Drop for Session {
    fn drop(&mut self) {
        self.cancel();
        self.wait();
    }
}
