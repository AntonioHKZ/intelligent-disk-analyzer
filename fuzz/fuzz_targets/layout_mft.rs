//! Montagem da runlist da MFT: registro 0 e "disco" arbitrários.
//! Erro ou runlist coerente, nunca pânico nem laço sem fim.
#![no_main]

use ida_ntfs::{mft_runlist, Geometry};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() < 1024 {
        return;
    }
    let (rec0, disk) = data.split_at(1024);
    let g = Geometry {
        bytes_per_sector: 512,
        bytes_per_cluster: 4096,
        record_size: 1024,
    };
    let mut read = |at: u64, n: usize| -> Result<Vec<u8>, ()> {
        if n > 1 << 20 {
            return Err(());
        }
        Ok((0..n as u64)
            .map(|i| {
                let p = at.wrapping_add(i) as usize;
                disk.get(p % disk.len().max(1)).copied().unwrap_or(0)
            })
            .collect())
    };
    if let Ok(runs) = mft_runlist(rec0, g, &mut read) {
        assert!(runs.iter().all(|r| r.clusters > 0));
    }
});
