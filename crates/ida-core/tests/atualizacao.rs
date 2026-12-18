//! Atualização do programa contra um servidor simulado (ADR 0017).

use ida_core::atualizacao::{check, download, load_settings, pending, save_settings, Settings};
use ida_rules::release::{announce, Release, Version};
use ida_store::DataDir;

const SEED: [u8; 32] = [5; 32];
const URL: &str = "https://exemplo/app/atualizacao.json";

fn v(s: &str) -> Version {
    Version::parse(s).unwrap()
}
fn anuncio(versao: &str) -> Vec<u8> {
    let r = Release {
        version: v(versao),
        size: 4,
        sha256: [1; 32],
        notes: "n".into(),
    };
    announce(&SEED, &r).into_bytes()
}
fn dados(nome: &str) -> (std::path::PathBuf, DataDir) {
    let p = std::env::temp_dir().join(format!("ida-atualizacao-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    let d = DataDir::open(&p).unwrap();
    (p, d)
}

#[test]
fn newer_is_kept_older_never_replaces_it() {
    let (p, d) = dados("ordem");
    let key = ida_rules::sign::public_of(&SEED);
    let atual = v("0.1.0-beta.1");
    let buscar = |versao: &'static str| {
        check(&d, &key, atual, URL, move |u, _| {
            assert_eq!(u, URL);
            Ok(anuncio(versao))
        })
        .unwrap()
        .map(|r| r.version)
    };
    assert_eq!(buscar("0.1.0-beta.1"), None);
    assert!(pending(&d, &key, atual).is_none());
    assert_eq!(buscar("0.1.0-beta.3"), Some(v("0.1.0-beta.3")));
    // Anúncio velho e legítimo servido de novo: a mais nova continua.
    assert_eq!(buscar("0.1.0-beta.2"), Some(v("0.1.0-beta.3")));
    // Depois de atualizar, o anúncio guardado deixa de valer.
    assert!(pending(&d, &key, v("0.1.0-beta.3")).is_none());
    // Anúncio trocado na pasta de dados: ignorado.
    std::fs::write(p.join("atualizacao/anuncio.json"), b"{}").unwrap();
    assert!(pending(&d, &key, atual).is_none());
    // Outra chave: recusado.
    assert!(check(&d, &[0; 32], atual, URL, |_, _| Ok(anuncio("9.0.0"))).is_err());
    let _ = std::fs::remove_dir_all(p);
}

#[test]
fn download_uses_the_name_from_the_version_and_keeps_one_installer() {
    let (p, d) = dados("baixar");
    std::fs::create_dir_all(p.join("atualizacao")).unwrap();
    std::fs::write(p.join("atualizacao/version.dll"), b"plantada").unwrap();
    for versao in ["0.1.0-beta.2", "0.1.0-beta.3"] {
        let r = Release {
            version: v(versao),
            size: 4,
            sha256: [1; 32],
            notes: String::new(),
        };
        let f = download(&d, &r, URL, |u, limite| {
            assert_eq!(
                u,
                format!("https://exemplo/app/IDA-{versao}-instalador.exe")
            );
            assert_eq!(limite, 4);
            Ok(b"MZ..".to_vec())
        })
        .unwrap();
        assert!(f.is_file());
        assert!(download(&d, &r, URL, |_, _| Ok(b"MZ".to_vec())).is_err());
    }
    let exes = std::fs::read_dir(p.join("atualizacao")).unwrap().count();
    assert_eq!(exes, 1);
    let _ = std::fs::remove_dir_all(p);
}

#[test]
fn settings_round_trip() {
    let (p, d) = dados("ajustes");
    assert_eq!(load_settings(&d), Settings::default());
    let s = Settings {
        check: false,
        last_check: 42,
        last_error: Some("sem rede".into()),
    };
    save_settings(&d, &s).unwrap();
    assert_eq!(load_settings(&d), s);
    let _ = std::fs::remove_dir_all(p);
}
