//! Saída arbitrária de FSCTL_READ_USN_JOURNAL: erro ou registros, nunca pânico.
#![no_main]

use ida_ntfs::usn::{parse_read_output, summarize};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok((_, records)) = parse_read_output(data) {
        let changes = summarize(&records);
        assert!(changes.len() <= records.len());
    }
});
