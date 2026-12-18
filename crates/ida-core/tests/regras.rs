//! Pacotes de regras baixados: busca, conferência, 3 versões, fixar e
//! adulteração na pasta de dados (ADR 0005). Sem rede: o servidor é simulado.

use std::cell::RefCell;
use std::path::PathBuf;

use ida_core::regras::*;
use ida_rules::sign::{self, Manifest};
use ida_store::DataDir;
const SEED: [u8; 32] = [9; 32];

fn pack_text(v: u32) -> String {
    format!(
        "formato = 1\nversao = {v}\nnome = \"teste\"\ndata = \"2026-12-13\"\n[[regra]]\nid = \"x\"\nonde = \"nome\"\nnome = \"a\"\ncategoria = \"cache\"\nseguranca = \"revisar\"\ntexto = \"t\"\n"
    )
}

fn published(v: u32) -> (Vec<u8>, Vec<u8>) {
    let bytes = pack_text(v).into_bytes();
    let m = Manifest {
        version: v,
        file: sign::file_name(v),
        size: bytes.len(),
        signature: sign::sign(&SEED, &bytes),
    };
    (sign::manifest_json(&m).into_bytes(), bytes)
}

struct Server {
    manifest: Vec<u8>,
    pack: Vec<u8>,
    asked: RefCell<Vec<String>>,
}
impl Server {
    fn new(v: u32) -> Self {
        let (manifest, pack) = published(v);
        Server {
            manifest,
            pack,
            asked: RefCell::default(),
        }
    }
    fn fetch(&self, url: &str, limit: usize) -> Result<Vec<u8>, String> {
        self.asked.borrow_mut().push(url.to_owned());
        let body = if url.ends_with("manifesto.json") {
            &self.manifest
        } else if url.ends_with(".toml") {
            &self.pack
        } else {
            return Err("404".into());
        };
        if body.len() > limit {
            return Err("grande".into());
        }
        Ok(body.clone())
    }
}

fn data() -> (DataDir, PathBuf) {
    static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let dir = std::env::temp_dir().join(format!(
        "ida-regras-{}-{}",
        std::process::id(),
        N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    (DataDir::open(&dir).unwrap(), dir)
}

const URL: &str = "https://exemplo/rel/manifesto.json";

#[test]
fn downloads_checks_keeps_three_and_pins() {
    let (d, dir) = data();
    let key = sign::public_of(&SEED);
    let emb = ida_rules::embedded();
    assert_eq!(choose(&emb, &stored(&d, &key), None).1, Origin::Embedded);

    for v in [5, 6, 7, 8] {
        let s = Server::new(v);
        assert_eq!(
            check(&d, &key, URL, |u, l| s.fetch(u, l)),
            Ok(Checked::Installed(v))
        );
        assert_eq!(
            s.asked.borrow()[1],
            format!("https://exemplo/rel/regras-{v}.toml")
        );
    }
    let st = stored(&d, &key);
    assert_eq!(st.iter().map(|s| s.version).collect::<Vec<_>>(), [8, 7, 6]);
    let (p, o) = choose(&emb, &st, None);
    assert_eq!((p.version, o), (8, Origin::Downloaded));
    // Fixar uma versão anterior (reverter), ou a embutida.
    assert_eq!(choose(&emb, &st, Some(6)).0.version, 6);
    assert_eq!(choose(&emb, &st, Some(emb.version)).1, Origin::Embedded);
    assert_eq!(
        choose(&emb, &st, Some(5)).0.version,
        8,
        "apagada: volta à mais nova"
    );

    // Nada mais novo: só o manifesto é pedido.
    let s = Server::new(7);
    assert_eq!(
        check(&d, &key, URL, |u, l| s.fetch(u, l)),
        Ok(Checked::UpToDate(8))
    );
    assert_eq!(s.asked.borrow().len(), 1);
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn tampered_files_are_refused_now_and_on_every_load() {
    let (d, dir) = data();
    let key = sign::public_of(&SEED);
    // Pacote trocado no caminho: nada é gravado.
    let mut s = Server::new(5);
    s.pack = pack_text(5).replace("revisar", "protegido").into_bytes();
    assert!(check(&d, &key, URL, |u, l| s.fetch(u, l)).is_err());
    assert!(stored(&d, &key).is_empty());
    // Outra chave: recusado.
    let s = Server::new(5);
    assert!(check(&d, &sign::public_of(&[1; 32]), URL, |u, l| s.fetch(u, l)).is_err());
    assert!(stored(&d, &key).is_empty());

    // Guardado certo, depois alterado na pasta de dados: deixa de valer.
    assert!(check(&d, &key, URL, |u, l| s.fetch(u, l)).is_ok());
    let emb = ida_rules::embedded();
    assert_eq!(choose(&emb, &stored(&d, &key), None).0.version, 5);
    std::fs::write(
        dir.join("regras").join("regras-5.toml"),
        pack_text(5).replace("\"t\"", "\"u\""),
    )
    .unwrap();
    let st = stored(&d, &key);
    assert!(st[0].pack.is_err());
    assert_eq!(choose(&emb, &st, None).1, Origin::Embedded);
    assert_eq!(choose(&emb, &st, Some(5)).1, Origin::Embedded);
    // Assinatura apagada: idem.
    std::fs::remove_file(dir.join("regras").join("regras-5.assinatura")).unwrap();
    assert!(stored(&d, &key)[0].pack.is_err());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn manifest_cannot_point_elsewhere_or_lie() {
    let (d, dir) = data();
    let key = sign::public_of(&SEED);
    // Manifesto anuncia 9, pacote assinado é da versão 5 (reaproveitado).
    let (_, p5) = published(5);
    let m = Manifest {
        version: 9,
        file: sign::file_name(9),
        size: p5.len(),
        signature: sign::sign(&SEED, &p5),
    };
    let s = Server {
        manifest: sign::manifest_json(&m).into_bytes(),
        pack: p5,
        asked: RefCell::default(),
    };
    assert!(check(&d, &key, URL, |u, l| s.fetch(u, l)).is_err());
    // Manifesto com outro endereço: recusado sem baixar nada.
    let mut s = Server::new(5);
    s.manifest = String::from_utf8(s.manifest)
        .unwrap()
        .replace("regras-5.toml", "https://outro/regras-5.toml")
        .into_bytes();
    assert!(check(&d, &key, URL, |u, l| s.fetch(u, l)).is_err());
    assert_eq!(s.asked.borrow().len(), 1);
    // Versão igual ou menor que a embutida: nem baixa.
    let s = Server::new(1);
    assert!(matches!(
        check(&d, &key, URL, |u, l| s.fetch(u, l)),
        Ok(Checked::UpToDate(_))
    ));
    assert!(stored(&d, &key).is_empty());
    std::fs::remove_dir_all(dir).ok();
}

#[test]
fn settings_round_trip() {
    let (d, dir) = data();
    assert_eq!(load_settings(&d), Settings::default());
    let s = Settings {
        update: false,
        pinned: Some(4),
        last_check: 123,
        last_error: Some("o servidor respondeu 404\nx".into()),
    };
    save_settings(&d, &s).unwrap();
    let back = load_settings(&d);
    assert_eq!(
        (back.update, back.pinned, back.last_check),
        (false, Some(4), 123)
    );
    assert_eq!(
        back.last_error.as_deref(),
        Some("o servidor respondeu 404 x")
    );
    std::fs::remove_dir_all(dir).ok();
}

/// O canal de verdade (rede): `cargo test -p ida-core --test regras canal -- --ignored --nocapture`.
#[test]
#[ignore]
fn canal_real() {
    let (d, dir) = data();
    let t = std::time::Instant::now();
    let r = check(&d, &sign::PUBLIC_KEY, MANIFEST_URL, ida_core::rede::get);
    println!("{r:?} em {:?}", t.elapsed());
    // Um endereço público qualquer, para conferir o caminho do WinHTTP.
    let r = ida_core::rede::get("https://github.com/robots.txt", 64 * 1024);
    println!("robots.txt: {:?}", r.map(|b| b.len()));
    let r = ida_core::rede::get("https://github.com/robots.txt", 10);
    println!("com limite 10: {r:?}");
    std::fs::remove_dir_all(dir).ok();
}
