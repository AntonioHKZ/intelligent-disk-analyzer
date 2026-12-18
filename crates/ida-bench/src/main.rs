//! ida-bench: mede os backends de varredura em uma unidade ou pasta.
//!
//! Somente leitura: não cria, altera nem apaga nada; o resultado vai para a saída padrão.
//!
//!   ida-bench C:\ --backend all
//!   ida-bench D:\Jogos --backend win-api --threads 8 --top 15
//!   ida-bench C:\ --backend mft --json

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use ida_index::{flags, Index};
use ida_scan::space::{explain, SpaceReport};
use ida_scan::{scan, Backend, ScanControl, ScanOptions, ScanOutcome};

struct Args {
    path: PathBuf,
    backends: Vec<Backend>,
    threads: usize,
    top: usize,
    json: bool,
    background: bool,
    /// Pasta de dados onde gravar um snapshot de cada análise (e lê-lo de volta).
    snapshot_dir: Option<PathBuf>,
    /// Ler a MFT pelo `ida-broker` (UAC se este processo não for administrador).
    via_broker: bool,
    /// Pasta de dados com snapshots: reusar o último se o volume não mudou.
    reuse_dir: Option<PathBuf>,
}

const USAGE: &str = "uso: ida-bench <caminho> [--backend portable|win-api|mft|all] [--threads N] [--top N] [--json] [--segundo-plano] [--snapshot <pasta de dados>] [--via-auxiliar] [--reusar <pasta de dados>]";

fn parse_args() -> Result<Args, String> {
    let mut it = std::env::args().skip(1);
    let mut a = Args {
        path: PathBuf::new(),
        backends: Vec::new(),
        threads: 0,
        top: 10,
        json: false,
        background: false,
        snapshot_dir: None,
        via_broker: false,
        reuse_dir: None,
    };
    let mut path = None;
    while let Some(x) = it.next() {
        match x.as_str() {
            "--backend" => {
                let v = it.next().ok_or("falta o valor de --backend")?;
                a.backends = match v.as_str() {
                    "portable" => vec![Backend::Portable],
                    "win-api" => vec![Backend::WinApi],
                    "mft" => vec![Backend::Mft],
                    "all" if cfg!(windows) => {
                        vec![Backend::Mft, Backend::WinApi, Backend::Portable]
                    }
                    "all" => vec![Backend::Portable],
                    _ => return Err(format!("backend desconhecido: {v}")),
                }
            }
            "--threads" => {
                a.threads = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--threads espera um número")?
            }
            "--top" => {
                a.top = it
                    .next()
                    .and_then(|v| v.parse().ok())
                    .ok_or("--top espera um número")?
            }
            "--json" => a.json = true,
            "--segundo-plano" => a.background = true,
            "--via-auxiliar" => a.via_broker = true,
            "--reusar" => {
                let v = it.next().ok_or("falta a pasta de --reusar")?;
                a.reuse_dir = Some(PathBuf::from(v));
            }
            "--snapshot" => {
                let v = it.next().ok_or("falta a pasta de --snapshot")?;
                a.snapshot_dir = Some(PathBuf::from(v));
            }
            "-h" | "--help" => return Err(USAGE.into()),
            _ if x.starts_with("--") => return Err(format!("opção desconhecida: {x}\n{USAGE}")),
            _ => path = Some(PathBuf::from(x)),
        }
    }
    a.path = path.ok_or(USAGE)?;
    if a.backends.is_empty() {
        a.backends = if cfg!(windows) {
            vec![Backend::WinApi]
        } else {
            vec![Backend::Portable]
        };
    }
    Ok(a)
}

fn gb(b: u64) -> String {
    format!("{:.2} GB", b as f64 / 1e9).replace('.', ",")
}

fn mb(b: u64) -> String {
    format!("{:.1} MB", b as f64 / 1e6).replace('.', ",")
}

fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o
}

fn count_flag(idx: &Index, f: u16) -> u64 {
    (0..idx.len() as u32)
        .filter(|&i| idx.flags(i) & f != 0)
        .count() as u64
}

fn space_json(r: &Option<SpaceReport>) -> String {
    let Some(r) = r else { return "null".into() };
    let known: Vec<String> = r
        .known
        .iter()
        .map(|k| {
            format!(
                "{{\"item\":\"{}\",\"bytes\":{}}}",
                esc(k.kind.describe()),
                k.bytes
            )
        })
        .collect();
    let causes: Vec<String> = r
        .causes
        .iter()
        .map(|c| format!("\"{}\"", esc(&c.describe())))
        .collect();
    format!(
        "{{\"volume_total\":{},\"volume_usado\":{},\"indice\":{},\"nao_contabilizado\":{},\"conhecidos\":[{}],\"residuo\":{},\"causas\":[{}]}}",
        r.volume_total,
        r.volume_used,
        r.indexed,
        r.unaccounted(),
        known.join(","),
        r.residual,
        causes.join(",")
    )
}

fn print_space(r: &SpaceReport) {
    let signed = |v: i64| {
        if v < 0 {
            format!("-{}", gb(v.unsigned_abs()))
        } else {
            gb(v as u64)
        }
    };
    println!("  espaço do volume:");
    println!("    {:>12}  usado no volume", gb(r.volume_used));
    println!("    {:>12}  somado pelo índice", gb(r.indexed));
    println!("    {:>12}  fora do índice", signed(r.unaccounted()));
    for k in &r.known {
        println!("    {:>12}    {}", gb(k.bytes), k.kind.describe());
    }
    println!("    {:>12}    não medido", signed(r.residual));
    for c in &r.causes {
        println!("                    - {}", c.describe());
    }
}

/// Último snapshot da raiz feito pelo mesmo backend: mostra se ainda vale e,
/// se o volume não mudou desde ele, devolve-o no lugar de uma nova leitura.
fn try_reuse(dir: &Path, root: &Path, b: Backend, json: bool) -> Option<ScanOutcome> {
    use ida_store::snapshot;
    use std::time::Instant;
    let d = ida_store::DataDir::open(dir).ok()?;
    let suffix = format!("-{}.idasnap", b.name());
    let rel = snapshot::list(&d, &root.to_string_lossy())
        .ok()?
        .into_iter()
        .rfind(|p| p.to_string_lossy().ends_with(&suffix))?;
    let t = Instant::now();
    let (meta, index) = snapshot::load(&d, &rel).ok()?;
    let load = t.elapsed();
    #[cfg(windows)]
    let f = ida_scan::freshness::assess_volume(meta.usn, root);
    #[cfg(not(windows))]
    let f = ida_scan::freshness::assess(meta.usn, None);
    if !json {
        println!(
            "── snapshot {}: {}",
            rel.file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
            f.describe()
        );
    }
    if f.needs_rescan() {
        return None;
    }
    Some(ScanOutcome {
        index,
        backend: b,
        elapsed: load,
        cancelled: false,
        counters: Default::default(),
        filesystem: meta.filesystem,
        media: ida_scan::storage::media_kind(root),
    })
}

/// Lê a MFT pelo `ida-broker` ao lado deste executável (ADR 0011). Já
/// elevado: inicia o auxiliar direto; senão, pede o UAC depois de conferir
/// as permissões do auxiliar (ADR 0004).
#[cfg(windows)]
fn mft_via_broker(root: &Path) -> Result<ScanOutcome, ida_scan::ScanError> {
    use ida_broker::protocol::ErrorCode;
    use ida_broker::session::{BrokerError, Session};
    use ida_scan::ScanError;
    let letter = root
        .to_str()
        .and_then(|s| s.chars().next())
        .filter(|c| c.is_ascii_alphabetic())
        .ok_or_else(|| {
            ScanError::Unsupported("o auxiliar lê a MFT de uma unidade, como C:\\".into())
        })?;
    let exe = std::env::current_exe()
        .map_err(ScanError::Io)?
        .with_file_name("ida-broker.exe");
    let to_scan = |e: BrokerError| match e {
        BrokerError::Remote {
            code: ErrorCode::NeedsElevation,
            ..
        } => ScanError::NeedsElevation,
        e => ScanError::Unsupported(e.to_string()),
    };
    let mut s = if ida_broker::session::is_elevated() {
        Session::start_same_privilege(&exe)
    } else {
        Session::start_elevated(&exe)
    }
    .map_err(to_scan)?;
    let r = s.read_mft(letter).map_err(to_scan)?;
    s.close();
    Ok(ScanOutcome {
        index: r.index,
        backend: Backend::Mft,
        elapsed: r.elapsed,
        cancelled: false,
        counters: ida_scan::ScanCounters {
            access_denied: r.counters.access_denied,
            reparse_skipped: r.counters.reparse_skipped,
            other_errors: r.counters.other_errors,
            corrupt_records: r.counters.corrupt_records,
        },
        filesystem: r.filesystem,
        media: ida_scan::storage::media_kind(root),
    })
}

#[cfg(not(windows))]
fn mft_via_broker(_: &Path) -> Result<ScanOutcome, ida_scan::ScanError> {
    Err(ida_scan::ScanError::Unsupported(
        "o ida-broker só existe no Windows".into(),
    ))
}

/// Grava o snapshot na pasta de dados, lê de volta e confere os totais.
#[cfg(windows)]
fn journal_position(root: &Path) -> Option<(u64, i64)> {
    ida_scan::usn::journal_position(root).map(|p| (p.journal_id, p.next_usn))
}

#[cfg(not(windows))]
fn journal_position(_: &Path) -> Option<(u64, i64)> {
    None
}

fn snapshot_round_trip(dir: &Path, root: &Path, o: &ScanOutcome, json: bool) -> Result<(), String> {
    use ida_store::snapshot::{self, SnapshotMeta};
    use std::time::{Instant, SystemTime, UNIX_EPOCH};
    let d = ida_store::DataDir::open(dir).map_err(|e| e.to_string())?;
    let meta = SnapshotMeta {
        root: o.index.name(Index::ROOT).to_owned(),
        backend: o.backend.name().to_owned(),
        filesystem: o.filesystem.clone(),
        created_unix: SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |t| t.as_secs()),
        usn: journal_position(root),
    };
    let t0 = Instant::now();
    let rel = snapshot::save(&d, &meta, &o.index).map_err(|e| e.to_string())?;
    let t_save = t0.elapsed().as_secs_f64();
    let size = std::fs::metadata(dir.join(&rel)).map_or(0, |m| m.len());
    let t1 = Instant::now();
    let (_, back) = snapshot::load(&d, &rel).map_err(|e| e.to_string())?;
    let t_load = t1.elapsed().as_secs_f64();
    let ok = back.len() == o.index.len()
        && back.totals(Index::ROOT) == o.index.totals(Index::ROOT)
        && back.stats() == o.index.stats();
    let per = size as f64 / o.index.len().max(1) as f64;
    if json {
        println!(
            "{{\"snapshot\":\"{}\",\"bytes\":{size},\"bytes_por_entrada\":{per:.1},\"gravar_s\":{t_save:.3},\"ler_s\":{t_load:.3},\"confere\":{ok}}}",
            esc(&rel.to_string_lossy())
        );
    } else {
        println!(
            "  snapshot           {} ({per:.1} bytes/entrada), gravado em {t_save:.2} s, lido em {t_load:.2} s, {}",
            mb(size),
            if ok { "confere" } else { "DIVERGE" }
        );
        println!("                     {}", dir.join(&rel).display());
    }
    if ok {
        Ok(())
    } else {
        Err("o snapshot lido não confere com o índice".into())
    }
}

fn report(o: &ScanOutcome, root: &Path, top: usize, json: bool) {
    let space = explain(root, o);
    let idx = &o.index;
    let t = idx.totals(Index::ROOT);
    let secs = o.elapsed.as_secs_f64().max(1e-9);
    let mem = idx.memory_bytes() as u64;
    let n = idx.len() as u64;
    let peak = peak_memory();
    let cloud = count_flag(idx, flags::CLOUD);
    let s = idx.stats();
    if json {
        let tops: Vec<String> = idx
            .largest_children(Index::ROOT, top)
            .iter()
            .map(|&c| {
                format!(
                    "{{\"nome\":\"{}\",\"alocado\":{},\"logico\":{}}}",
                    esc(idx.name(c)),
                    idx.totals(c).allocated,
                    idx.totals(c).logical
                )
            })
            .collect();
        println!(
            "{{\"backend\":\"{}\",\"sistema_arquivos\":{},\"midia\":\"{}\",\"cancelado\":{},\"segundos\":{:.3},\"entradas\":{},\"arquivos\":{},\"logico\":{},\"alocado\":{},\"hardlinks_duplicados\":{},\"orfaos\":{},\"nos_em_ciclo\":{},\"reparse_ignorados\":{},\"acesso_negado\":{},\"outros_erros\":{},\"registros_corrompidos\":{},\"placeholders_nuvem\":{},\"memoria_indice\":{},\"bytes_por_entrada\":{:.1},\"pico_memoria_processo\":{},\"espaco\":{},\"maiores\":[{}]}}",
            o.backend.name(),
            o.filesystem.as_deref().map_or("null".into(), |f| format!("\"{}\"", esc(f))),
            o.media.name(),
            o.cancelled,
            secs,
            n,
            t.files,
            t.logical,
            t.allocated,
            s.hardlink_dups,
            s.orphans,
            s.cycle_nodes,
            o.counters.reparse_skipped,
            o.counters.access_denied,
            o.counters.other_errors,
            o.counters.corrupt_records,
            cloud,
            mem,
            mem as f64 / n.max(1) as f64,
            peak.map_or("null".into(), |p| p.to_string()),
            space_json(&space),
            tops.join(",")
        );
        return;
    }
    println!(
        "── backend {} ({}) ─────────────────────",
        o.backend.name(),
        o.filesystem
            .as_deref()
            .unwrap_or("sistema de arquivos não informado")
    );
    if o.cancelled {
        println!("  CANCELADO: resultado parcial");
    }
    println!("  disco              {}", o.media.name());
    println!(
        "  tempo              {:.2} s  ({:.0} entradas/s)",
        secs,
        n as f64 / secs
    );
    println!("  entradas           {n}  ({} arquivos)", t.files);
    println!("  tamanho lógico     {}", gb(t.logical));
    println!("  espaço alocado     {}", gb(t.allocated));
    println!(
        "  hard links extras  {} (contados uma vez)",
        s.hardlink_dups
    );
    println!("  reparse ignorados  {}", o.counters.reparse_skipped);
    println!("  acesso negado      {} pastas", o.counters.access_denied);
    println!("  placeholders nuvem {cloud}");
    if s.orphans + s.cycle_nodes + o.counters.corrupt_records + o.counters.other_errors > 0 {
        println!(
            "  anomalias          órfãos {}, em ciclo {}, registros corrompidos {}, outros erros {}",
            s.orphans, s.cycle_nodes, o.counters.corrupt_records, o.counters.other_errors
        );
    }
    if s.orphans > 0 {
        if let Some(b) = idx.find_child(Index::ROOT, "<sem pasta pai>") {
            println!("  maiores órfãos (pai ausente no índice):");
            for c in idx.largest_children(b, top) {
                println!("    {:>12}  {}", gb(idx.totals(c).allocated), idx.name(c));
            }
        }
    }
    println!(
        "  memória do índice  {}  ({:.1} bytes/entrada)",
        mb(mem),
        mem as f64 / n.max(1) as f64
    );
    if let Some(p) = peak {
        println!("  pico do processo   {}", mb(p));
    }
    if let Some(r) = &space {
        print_space(r);
    }
    println!("  maiores itens na raiz:");
    for c in idx.largest_children(Index::ROOT, top) {
        let tt = idx.totals(c);
        let mark = if idx.flags(c) & flags::ACCESS_DENIED != 0 {
            "  [inacessível]"
        } else {
            ""
        };
        println!("    {:>12}  {}{}", gb(tt.allocated), idx.name(c), mark);
    }
    println!("  maiores arquivos:");
    for c in idx.largest_files(top) {
        println!(
            "    {:>12}  {}",
            gb(idx.own_size(c).1),
            idx.path(c, std::path::MAIN_SEPARATOR)
        );
    }
}

#[cfg(target_os = "linux")]
fn peak_memory() -> Option<u64> {
    let s = std::fs::read_to_string("/proc/self/status").ok()?;
    let line = s.lines().find(|l| l.starts_with("VmHWM:"))?;
    let kb: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kb * 1024)
}

#[cfg(windows)]
fn peak_memory() -> Option<u64> {
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    // SAFETY: estrutura zerada com o campo de tamanho preenchido.
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS = std::mem::zeroed();
        c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
        (GetProcessMemoryInfo(GetCurrentProcess(), &mut c, c.cb) != 0)
            .then_some(c.PeakWorkingSetSize as u64)
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
fn peak_memory() -> Option<u64> {
    None
}

fn main() {
    let a = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            std::process::exit(2);
        }
    };
    let mut results: Vec<(Backend, u64, u64)> = Vec::new();
    for b in &a.backends {
        if let Some(d) = &a.reuse_dir {
            if let Some(o) = try_reuse(d, &a.path, *b, a.json) {
                report(&o, &a.path, a.top, a.json);
                continue;
            }
        }
        let ctl = ScanControl::default();
        let done = AtomicBool::new(false);
        let r = std::thread::scope(|s| {
            if !a.json {
                s.spawn(|| {
                    while !done.load(Ordering::Relaxed) {
                        std::thread::sleep(Duration::from_millis(500));
                        eprint!(
                            "\r  {}: {} entradas…",
                            b.name(),
                            ctl.entries.load(Ordering::Relaxed)
                        );
                    }
                    eprint!("\r{:60}\r", "");
                });
            }
            let r = if *b == Backend::Mft && a.via_broker {
                mft_via_broker(&a.path)
            } else {
                scan(
                    &a.path,
                    *b,
                    &ScanOptions {
                        threads: a.threads,
                        background_io: a.background,
                    },
                    &ctl,
                )
            };
            done.store(true, Ordering::Relaxed);
            r
        });
        match r {
            Ok(o) => {
                report(&o, &a.path, a.top, a.json);
                if let Some(d) = &a.snapshot_dir {
                    if let Err(e) = snapshot_round_trip(d, &a.path, &o, a.json) {
                        eprintln!("snapshot: {e}");
                    }
                }
                let t = o.index.totals(Index::ROOT);
                results.push((*b, t.logical, t.allocated));
            }
            Err(e) if a.json => println!(
                "{{\"backend\":\"{}\",\"erro\":\"{}\"}}",
                b.name(),
                esc(&e.to_string())
            ),
            Err(e) => println!("── backend {}: {e}", b.name()),
        }
    }
    if results.len() > 1 && !a.json {
        let (rb, _, ra) = results[0];
        println!("── comparação com {} ─────────────────────", rb.name());
        for &(b, _, al) in &results[1..] {
            let d = al as i128 - ra as i128;
            println!(
                "  {:<9} alocado {}  (diferença {}{})",
                b.name(),
                gb(al),
                if d < 0 { "-" } else { "+" },
                gb(d.unsigned_abs() as u64)
            );
        }
        println!("  A MFT inclui metadados do NTFS e pastas que a enumeração não consegue abrir;");
        println!("  diferenças grandes viram casos de teste na Fase 1.");
    }
}
