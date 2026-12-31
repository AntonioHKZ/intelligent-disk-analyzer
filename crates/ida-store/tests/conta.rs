//! Uma pasta de dados por conta do Windows (ADR 0004) e a passagem dos dados da
//! 0.1.0-beta.1.
#![cfg(windows)]

use std::path::{Path, PathBuf};

use ida_store::{migrate, DataDir, Refusal, StoreError};

struct Temp(PathBuf);
impl Temp {
    fn new(tag: &str) -> Self {
        let p = std::env::temp_dir().join(format!("ida-conta-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Temp(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn icacls(p: &Path) -> String {
    let o = std::process::Command::new("icacls")
        .arg(p)
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn each_account_gets_a_closed_folder() {
    let t = Temp::new("fechada");
    let raiz = t.0.join("contas");
    let d = DataDir::open_for_account(&raiz).unwrap();
    let nome = d.root().file_name().unwrap().to_str().unwrap().to_owned();
    assert!(nome.starts_with("S-1-5-"), "{nome}");
    d.write(Path::new("regras/a.txt"), b"x").unwrap();
    // Só três donos de acesso, nada herdado da pasta de cima.
    let acl = icacls(d.root());
    assert_eq!(acl.matches("(OI)(CI)(F)").count(), 3, "{acl}");
    assert!(!acl.contains("(I)"), "{acl}");
    // Abrir de novo usa a mesma pasta, com os dados.
    let de_novo = DataDir::open_for_account(&raiz).unwrap();
    assert_eq!(de_novo.root(), d.root());
    assert_eq!(de_novo.read(Path::new("regras/a.txt")).unwrap(), b"x");
}

#[test]
fn a_junction_in_place_of_the_account_folder_is_refused() {
    let t = Temp::new("juncao");
    let raiz = t.0.join("contas");
    let minha = DataDir::open_for_account(&raiz).unwrap().root().to_owned();
    std::fs::remove_dir_all(&minha).unwrap();
    let alvo = t.0.join("alvo");
    std::fs::create_dir(&alvo).unwrap();
    let st = std::process::Command::new("cmd")
        .args(["/C", "mklink", "/J"])
        .args([&minha, &alvo])
        .output()
        .unwrap();
    assert!(st.status.success());
    assert!(matches!(
        DataDir::open_for_account(&raiz),
        Err(StoreError::Refused(Refusal::ReparsePoint))
    ));
    assert_eq!(std::fs::read_dir(&alvo).unwrap().count(), 0);
    std::fs::remove_dir(&minha).unwrap();
}

#[test]
fn old_data_moves_once_and_nothing_is_overwritten() {
    let t = Temp::new("migrar");
    let velha = t.0.join("data");
    let por = |rel: &str, b: &[u8]| {
        let p = velha.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b).unwrap();
    };
    por("anotacoes/C.tsv", b"nota");
    por("operacoes/historico/1.tsv", b"feito");
    por("snapshots/C-1.idx", &[7; 100_000]);
    por("webview/cache/x", b"lixo");
    por("atualizacao/IDA-instalador.exe", b"MZ");
    let d = DataDir::open_for_account(&t.0.join("contas")).unwrap();
    assert_eq!(migrate(&velha, &d).unwrap(), 3);
    assert_eq!(d.read(Path::new("anotacoes/C.tsv")).unwrap(), b"nota");
    assert_eq!(
        d.read(Path::new("snapshots/C-1.idx")).unwrap(),
        [7; 100_000]
    );
    assert!(!d.root().join("webview").exists());
    assert!(!velha.exists(), "a pasta antiga sai");
    assert_eq!(migrate(&velha, &d).unwrap(), 0);

    // O que já existe na nova fica, e a cópia antiga também.
    por("anotacoes/C.tsv", b"outra");
    por("anotacoes/D.tsv", b"nova");
    assert_eq!(migrate(&velha, &d).unwrap(), 1);
    assert_eq!(d.read(Path::new("anotacoes/C.tsv")).unwrap(), b"nota");
    assert_eq!(
        std::fs::read(velha.join("anotacoes/C.tsv")).unwrap(),
        b"outra"
    );
}

/// Numa instalação de verdade, com duas contas (`.github/instalador.ps1`):
/// `IDA_CONTAS` é a pasta `contas` e `IDA_VIZINHA`, se houver, a de outra conta.
#[test]
#[ignore = "precisa do programa instalado"]
fn installed_accounts_are_separate() {
    let contas = PathBuf::from(std::env::var("IDA_CONTAS").unwrap());
    let d = DataDir::open_for_account(&contas).unwrap();
    d.write(Path::new("historico/C.csv"), b"minhas pastas")
        .unwrap();
    assert_eq!(
        d.read(Path::new("historico/C.csv")).unwrap(),
        b"minhas pastas"
    );
    println!("CONTA={}", d.root().display());
    if let Ok(v) = std::env::var("IDA_VIZINHA") {
        let v = Path::new(&v);
        assert_ne!(v, d.root());
        assert!(
            std::fs::read_dir(v).is_err(),
            "listou a pasta da outra conta"
        );
        assert!(std::fs::read(v.join("historico/C.csv")).is_err(), "leu");
        assert!(std::fs::write(v.join("x"), b"x").is_err(), "gravou");
        assert!(
            std::fs::rename(v, contas.join("roubada")).is_err(),
            "renomeou"
        );
        assert!(
            std::fs::write(contas.join("x"), b"x").is_err(),
            "gravou solto"
        );
        let programa = contas.parent().unwrap();
        assert!(
            std::fs::write(programa.join("x.dll"), b"x").is_err(),
            "plantou DLL"
        );
        println!("VIZINHA FECHADA");
    }
}
