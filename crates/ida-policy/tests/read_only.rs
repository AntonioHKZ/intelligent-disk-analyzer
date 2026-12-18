//! Falha o build se algum crate de produção usar APIs de escrita.

use std::path::{Path, PathBuf};

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            rust_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn production_code_is_read_only() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut found = Vec::new();
    let mut checked = 0;
    for c in std::fs::read_dir(crates).unwrap().flatten() {
        let name = c.file_name().to_string_lossy().into_owned();
        if name == "ida-policy" {
            continue;
        }
        let writer = ida_policy::ALLOWED_WRITERS.contains(&name.as_str());
        let pipe_only = ida_policy::PIPE_WRITERS.contains(&name.as_str());
        let guarded = c.path().join("src").join(ida_policy::GUARDED_FILE);
        if writer || pipe_only {
            assert!(
                guarded.is_file(),
                "{name} grava, mas não tem src/{}",
                ida_policy::GUARDED_FILE
            );
        }
        if pipe_only {
            // ADR 0011: no arquivo guardado, só escrita em pipe, com a trava do prefixo.
            let src = std::fs::read_to_string(&guarded).unwrap();
            assert!(
                src.contains(ida_policy::PIPE_GUARD),
                "{name}: src/guarded.rs sem a trava de nome de pipe"
            );
            for (line, term) in ida_policy::violations(&src) {
                if !ida_policy::PIPE_TERMS.contains(&term) {
                    found.push(format!(
                        "{}:{line}: {term} (só pipe é aceito)",
                        guarded.display()
                    ));
                }
            }
        }
        let mut files = Vec::new();
        rust_files(&c.path().join("src"), &mut files);
        for f in files {
            // ADR 0010: num crate que grava, só o arquivo guardado pode usar APIs de escrita.
            if (writer || pipe_only) && f == guarded {
                continue;
            }
            checked += 1;
            let src = std::fs::read_to_string(&f).unwrap();
            for (line, term) in ida_policy::violations(&src) {
                found.push(format!("{}:{line}: {term}", f.display()));
            }
        }
    }
    assert!(
        checked > 5,
        "nenhum arquivo verificado: estrutura do repositório mudou?"
    );
    assert!(
        found.is_empty(),
        "APIs de escrita fora do executor:\n{}",
        found.join("\n")
    );
}

/// ADR 0015: o executor só é usado pelo app (nem o núcleo nem os provedores
/// podem chamá-lo), e ele não depende de nenhum outro crate do projeto.
#[test]
fn only_the_app_uses_the_executor() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for c in std::fs::read_dir(crates).unwrap().flatten() {
        let name = c.file_name().to_string_lossy().into_owned();
        let toml = std::fs::read_to_string(c.path().join("Cargo.toml")).unwrap_or_default();
        let deps = toml
            .lines()
            .filter(|l| l.trim_start().starts_with("ida-exec"));
        if name != "ida-exec" && !ida_policy::EXECUTOR_USERS.contains(&name.as_str()) {
            assert_eq!(deps.count(), 0, "{name} depende de ida-exec");
        }
        if name == "ida-exec" {
            assert!(
                !toml.lines().any(|l| l.trim_start().starts_with("ida-")),
                "ida-exec depende de outro crate do projeto"
            );
        }
    }
}

/// ADR 0014 e 0016: resumir conteúdo só nos leitores permitidos, e sem baixar da nuvem.
#[test]
fn content_is_read_in_known_places_without_cloud_recall() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let readers: Vec<PathBuf> = ida_policy::CONTENT_READERS
        .iter()
        .map(|(k, f)| crates.join(k).join("src").join(f))
        .collect();
    for reader in &readers {
        let src = std::fs::read_to_string(reader).expect("leitor de conteúdo");
        let code: String = src
            .lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            code.contains(ida_policy::NO_RECALL),
            "{} abre arquivos sem {}",
            reader.display(),
            ida_policy::NO_RECALL
        );
    }
    let mut fora = Vec::new();
    for c in std::fs::read_dir(crates).unwrap().flatten() {
        if c.file_name() == "ida-policy" {
            continue; // a lista de termos mora aqui
        }
        let mut files = Vec::new();
        rust_files(&c.path().join("src"), &mut files);
        for f in files {
            if readers.contains(&f) {
                continue;
            }
            let s = std::fs::read_to_string(&f).unwrap();
            for t in ida_policy::CONTENT_HASH_TERMS {
                if s.lines()
                    .any(|l| l.split("//").next().unwrap_or("").contains(t))
                {
                    fora.push(format!("{}: {t}", f.display()));
                }
            }
        }
    }
    assert!(
        fora.is_empty(),
        "hash de conteúdo fora dos leitores:\n{}",
        fora.join("\n")
    );
}

/// ADR 0015: iniciar programas só no auxiliar e no executor.
#[test]
fn processes_start_only_where_allowed() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut fora = Vec::new();
    for c in std::fs::read_dir(crates).unwrap().flatten() {
        let name = c.file_name().to_string_lossy().into_owned();
        if name == "ida-policy" || name == "ida-bench" {
            continue; // a lista mora aqui; o ida-bench é ferramenta de medição
        }
        let mut files = Vec::new();
        rust_files(&c.path().join("src"), &mut files);
        for f in files {
            let file = f.file_name().unwrap().to_string_lossy().into_owned();
            if ida_policy::PROCESS_STARTERS.contains(&(name.as_str(), file.as_str())) {
                continue;
            }
            let s = std::fs::read_to_string(&f).unwrap();
            for t in ida_policy::PROCESS_TERMS {
                if s.lines()
                    .any(|l| l.split("//").next().unwrap_or("").contains(t))
                {
                    fora.push(format!("{}: {t}", f.display()));
                }
            }
        }
    }
    assert!(
        fora.is_empty(),
        "programas iniciados fora do permitido:\n{}",
        fora.join("\n")
    );
}
