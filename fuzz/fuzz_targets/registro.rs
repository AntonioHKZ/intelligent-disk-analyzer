//! Bytes arbitrários como registro da MFT: o parser nunca pode entrar em pânico.
#![no_main]

use ida_ntfs::{parse_record, unnamed_data_runlist};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    for bps in [512, 4096] {
        let mut buf = data.to_vec();
        if let Ok(r) = parse_record(&mut buf, bps) {
            let _ = r.allocated_on_disk(4096);
            let _ = r.ads_allocated_on_disk(4096);
            let _ = unnamed_data_runlist(&buf);
        }
    }
});
