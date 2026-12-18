//! Runlists arbitrárias: erro ou trechos coerentes, nunca pânico.
#![no_main]

use ida_ntfs::decode_runlist;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(runs) = decode_runlist(data) {
        for r in runs {
            assert!(r.clusters > 0, "trecho vazio aceito");
        }
    }
});
