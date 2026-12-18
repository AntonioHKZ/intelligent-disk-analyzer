//! Confere os backends contra o corpus de testes (`scripts/corpus`).
//!
//! Só roda com `IDA_CORPUS` apontando para a raiz de um corpus criado por
//! `New-IdaTestCorpus.ps1` (disco virtual ou modo pasta). Lê o
//! `expected.json` gravado pelo script e confere cada cenário em cada backend
//! disponível. Limitações de um backend que não são defeitos aparecem como
//! "diferença conhecida" na saída e não reprovam o teste.
#![cfg(windows)]

use std::path::{Path, PathBuf};

use ida_index::{flags, Index, NodeId};
use ida_scan::{scan, Backend, ScanControl, ScanError, ScanOptions, ScanOutcome};
use serde_json::Value;

/// Processo com token elevado (administrador)?
fn elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    // SAFETY: token do próprio processo, aberto só para consulta e fechado em seguida;
    // a estrutura de saída tem o tamanho informado.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut e as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && e.TokenIsElevated != 0
    }
}

fn is_volume_root(p: &Path) -> bool {
    let s = p.to_string_lossy();
    let b = s.as_bytes();
    b.len() == 3 && b[0].is_ascii_alphabetic() && &b[1..] == b":\\"
}

fn count_flag(idx: &Index, n: NodeId, f: u16) -> u64 {
    let mut total = u64::from(idx.flags(n) & f != 0);
    for c in idx.children(n) {
        total += count_flag(idx, c, f);
    }
    total
}

/// Soma do alocado dos arquivos de uma subárvore (sem o índice das pastas).
fn files_allocated(idx: &Index, n: NodeId) -> u64 {
    let own = if idx.is_dir(n) || idx.flags(n) & flags::HARDLINK_DUP != 0 {
        0
    } else {
        idx.own_size(n).1
    };
    own + idx
        .children(n)
        .map(|c| files_allocated(idx, c))
        .sum::<u64>()
}

struct Report {
    errors: Vec<String>,
    known: Vec<String>,
}

impl Report {
    fn check(&mut self, ok: bool, what: String) {
        if !ok {
            self.errors.push(what);
        }
    }
}

fn check_backend(out: &ScanOutcome, exp: &Value, elevated: bool, r: &mut Report) {
    let b = out.backend;
    let tag = b.name();
    let idx = &out.index;
    let portable = b == Backend::Portable;
    let mft = b == Backend::Mft;
    let st = idx.stats();
    r.check(
        st.orphans == 0 && st.cycle_nodes == 0 && out.counters.corrupt_records == 0,
        format!(
            "{tag}: órfãos {}, em ciclo {}, corrompidos {}",
            st.orphans, st.cycle_nodes, out.counters.corrupt_records
        ),
    );
    let scenarios = exp["scenarios"].as_object().expect("scenarios");
    for (name, s) in scenarios {
        let Some(n) = idx.lookup([name.as_str()]) else {
            r.errors
                .push(format!("{tag}/{name}: cenário não encontrado no índice"));
            continue;
        };
        let t = idx.totals(n);
        let dups = s["hardlink_dups"].as_u64().unwrap_or(0);
        // O backend portátil não deduplica hard links: cada nome conta inteiro.
        let names = if portable { 1 + dups } else { 1 };

        if let Some(files) = s["files"].as_u64() {
            let want = if portable { files + dups } else { files };
            r.check(
                t.files as u64 == want,
                format!("{tag}/{name}: {} arquivos, esperado {want}", t.files),
            );
        }
        if let Some(logical) = s["logical"].as_u64() {
            let want = logical * names;
            r.check(
                t.logical == want,
                format!("{tag}/{name}: lógico {}, esperado {want}", t.logical),
            );
        }
        if s.get("hardlink_dups").is_some() && !portable {
            let got = count_flag(idx, n, flags::HARDLINK_DUP);
            r.check(
                got == dups,
                format!("{tag}/{name}: {got} hard links duplicados, esperado {dups}"),
            );
        }
        if let Some(ads) = s["ads_bytes"].as_u64() {
            let main = s["logical"].as_u64().unwrap_or(0);
            if mft {
                r.check(
                    t.allocated >= ads + main.min(1),
                    format!("{tag}/{name}: alocado {} sem o ADS de {ads}", t.allocated),
                );
            } else if t.allocated < ads {
                r.known.push(format!("{tag}/{name}: ADS de {ads} bytes fora do alocado ({}); só a MFT enxerga fluxos alternativos sem abrir cada arquivo", t.allocated));
            }
        }
        if let Some(max) = s["allocated_max"].as_u64() {
            if portable {
                r.known.push(format!(
                    "{tag}/{name}: alocado = lógico ({}), o std::fs não informa o espaço alocado",
                    t.allocated
                ));
            } else {
                r.check(
                    t.allocated <= max,
                    format!("{tag}/{name}: alocado {}, máximo {max}", t.allocated),
                );
            }
        }
        if s["allocated_less_than_logical"].as_bool() == Some(true) {
            if portable {
                r.known
                    .push(format!("{tag}/{name}: compressão invisível ao std::fs"));
            } else {
                r.check(
                    t.allocated < t.logical,
                    format!(
                        "{tag}/{name}: alocado {} não é menor que o lógico {}",
                        t.allocated, t.logical
                    ),
                );
            }
        }
        if s["follow"].as_bool() == Some(false) {
            let links: Vec<NodeId> = idx
                .children(n)
                .filter(|&c| idx.flags(c) & flags::REPARSE != 0)
                .collect();
            r.check(
                !links.is_empty(),
                format!("{tag}/{name}: ponto de reanálise não marcado"),
            );
            for l in links {
                r.check(
                    idx.children(l).next().is_none(),
                    format!("{tag}/{name}: o link {} foi seguido", idx.name(l)),
                );
            }
        }
        if s["flagged_when_not_admin"].as_bool() == Some(true) {
            let denied = idx.flags(n) & flags::ACCESS_DENIED != 0;
            if elevated || mft {
                r.check(
                    !denied,
                    format!("{tag}/{name}: marcada inacessível com administrador"),
                );
            } else {
                r.check(
                    denied,
                    format!("{tag}/{name}: pasta sem permissão não foi marcada inacessível"),
                );
                r.check(
                    t.files == 0,
                    format!("{tag}/{name}: arquivos contados numa pasta inacessível"),
                );
            }
        }
        if mft && name == "tiny-resident" {
            // Arquivos de 100 bytes ficam dentro do registro da MFT: nenhum cluster.
            let a = files_allocated(idx, n);
            r.check(
                a == 0,
                format!("{tag}/{name}: arquivos residentes com {a} bytes alocados"),
            );
        }
    }
}

#[test]
fn corpus_matches_expected() {
    let Some(root) = std::env::var_os("IDA_CORPUS").map(PathBuf::from) else {
        eprintln!("IDA_CORPUS não definido: teste do corpus ignorado");
        return;
    };
    let raw = std::fs::read_to_string(root.join("expected.json")).expect("expected.json do corpus");
    let exp: Value =
        serde_json::from_str(raw.trim_start_matches('\u{feff}')).expect("expected.json válido");
    let elevated = elevated();
    eprintln!(
        "corpus {} ({}, modo {}), administrador: {elevated}",
        root.display(),
        exp["filesystem"].as_str().unwrap_or("?"),
        exp["mode"].as_str().unwrap_or("vhdx"),
    );

    let mut r = Report {
        errors: Vec::new(),
        known: Vec::new(),
    };
    let mut ran = 0;
    for b in [Backend::Mft, Backend::WinApi, Backend::Portable] {
        if b == Backend::Mft && !is_volume_root(&root) {
            eprintln!("  mft: pulado (o corpus não é a raiz de um volume)");
            continue;
        }
        match scan(&root, b, &ScanOptions::default(), &ScanControl::default()) {
            Ok(out) => {
                let before = r.errors.len();
                check_backend(&out, &exp, elevated, &mut r);
                eprintln!(
                    "  {}: {} entradas em {:.2} s, {} divergência(s)",
                    b.name(),
                    out.index.len(),
                    out.elapsed.as_secs_f64(),
                    r.errors.len() - before
                );
                ran += 1;
            }
            Err(ScanError::NeedsElevation) => {
                eprintln!("  {}: pulado (exige administrador)", b.name())
            }
            Err(ScanError::Unsupported(m)) => eprintln!("  {}: pulado ({m})", b.name()),
            Err(e) => r.errors.push(format!("{}: falhou: {e}", b.name())),
        }
    }
    for k in &r.known {
        eprintln!("  diferença conhecida: {k}");
    }
    assert!(ran > 0, "nenhum backend rodou");
    assert!(
        r.errors.is_empty(),
        "divergências no corpus:\n  {}",
        r.errors.join("\n  ")
    );
}
