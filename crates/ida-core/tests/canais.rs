//! Os canais publicados de verdade, pelo mesmo código que o programa usa
//! (WinHTTP, chaves embutidas). Acessa a internet: só roda quando pedido.
//! `cargo test -p ida-core --test canais -- --ignored --nocapture`

use ida_store::DataDir;

fn dados(nome: &str) -> (std::path::PathBuf, DataDir) {
    let p = std::env::temp_dir().join(format!("ida-canais-{nome}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&p);
    std::fs::create_dir_all(&p).unwrap();
    let d = DataDir::open(&p).unwrap();
    (p, d)
}

#[test]
#[ignore = "acessa a internet"]
fn published_channels_answer() {
    let (p, d) = dados("regras");
    let r = ida_core::regras::check(
        &d,
        &ida_rules::sign::PUBLIC_KEY,
        ida_core::regras::MANIFEST_URL,
        ida_core::rede::get,
    );
    println!("regras: {r:?}");
    assert!(r.is_ok(), "{r:?}");
    let _ = std::fs::remove_dir_all(p);

    let (p, d) = dados("app");
    let atual = ida_rules::release::Version::parse(env!("CARGO_PKG_VERSION")).unwrap();
    let a = ida_core::atualizacao::check(
        &d,
        &ida_rules::release::PUBLIC_KEY,
        atual,
        ida_core::atualizacao::ANNOUNCE_URL,
        ida_core::rede::get,
    );
    println!(
        "programa {atual}: {:?}",
        a.as_ref()
            .map(|r| r.as_ref().map(|r| r.version.to_string()))
    );
    assert!(a.is_ok(), "{a:?}");
    let _ = std::fs::remove_dir_all(p);
}
