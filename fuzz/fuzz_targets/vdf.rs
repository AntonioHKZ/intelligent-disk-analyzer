//! Texto arbitrário como VDF do Steam: erro ou árvore, nunca pânico.
#![no_main]

use ida_identify::vdf::{parse, Vdf};
use libfuzzer_sys::fuzz_target;

fn walk(v: &Vdf, depth: usize) {
    assert!(depth <= ida_identify::vdf::MAX_DEPTH + 1);
    for (k, x) in v.entries() {
        let _ = v.get(k);
        walk(x, depth + 1);
    }
}

fuzz_target!(|data: &[u8]| {
    if let Ok(v) = parse(data) {
        walk(&v, 0);
    }
});
