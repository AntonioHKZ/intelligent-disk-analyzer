//! Texto arbitrário como pacote de regras: recusado inteiro ou aceito, nunca
//! pânico; um pacote aceito nunca tem "pode ser movido" e aplica-se sem pânico.
//! Os mesmos bytes também passam como manifesto e como pacote assinado.
#![no_main]

use ida_classify::builtin::Context;
use ida_classify::Safety;
use ida_index::{flags, EntryMeta, IndexBuilder};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(m) = ida_rules::sign::parse_manifest(data) {
        assert_eq!(m.file, ida_rules::sign::file_name(m.version));
    }
    // Sem a chave privada, nenhum anúncio de versão confere.
    assert!(ida_rules::release::parse_announcement(&ida_rules::release::PUBLIC_KEY, data).is_err());
    if let Some(v) = std::str::from_utf8(data).ok().and_then(ida_rules::release::Version::parse) {
        assert_eq!(v.to_string().as_bytes(), data);
    }
    if data.len() >= 64 {
        let (sig, pack) = data.split_at(64);
        // Sem a chave privada, nada confere.
        assert!(ida_rules::sign::verify(pack, sig.try_into().unwrap()).is_err());
    }
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    let Ok(pack) = ida_rules::parse(text) else {
        return;
    };
    assert!(pack.rules.iter().all(|r| r.safety != Safety::Movable));
    let mut b = IndexBuilder::new(0, "C:");
    for (key, parent, name) in [(1, 0, "Windows"), (2, 1, "WinSxS"), (3, 0, "Users"), (4, 3, "a"), (5, 4, "node_modules")] {
        b.push(name, EntryMeta { key, parent_key: parent, flags: flags::DIR, ..Default::default() });
    }
    let idx = b.finish();
    let ctx = Context { volume_root: true, system_volume: true, current_user: Some("a".into()) };
    let _ = ida_rules::claims(&idx, &ctx, &pack);
});
