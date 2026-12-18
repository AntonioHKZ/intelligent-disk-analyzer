//! Texto arbitrário como caminho para o executor (Fase 5): o que ele aceita
//! obedece sempre às regras (absoluto, curto, sem curingas, sem "..", fora dos
//! lugares que ele nunca toca). Só a conferência do texto: nada toca o disco.
#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Ok(p) = std::str::from_utf8(data) else {
        return;
    };
    if ida_exec::check_path(p).is_err() {
        return;
    }
    let b = p.as_bytes();
    assert!(b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\', "{p}");
    assert!(p.encode_utf16().count() < ida_exec::MAX_PATH, "{p}");
    assert!(!p.contains(['*', '?', '/', '"', '<', '>', '|']) && !p[2..].contains(':'), "{p}");
    let partes: Vec<String> = p[3..].split('\\').map(str::to_lowercase).collect();
    assert!(partes.iter().all(|x| !x.is_empty() && x != "." && x != ".."), "{p}");
    let primeira = partes[0].as_str();
    assert!(
        !["windows", "program files", "program files (x86)", "$recycle.bin", "system volume information"].contains(&primeira),
        "{p}"
    );
    assert!(!(primeira == "users" && partes.len() <= 2), "{p}");
});
