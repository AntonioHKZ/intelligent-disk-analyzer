//! Leitura de snapshots arbitrários (índice e arquivo completo): erro ou
//! índice coerente, nunca pânico nem laço sem fim.
#![no_main]

use ida_index::Index;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(idx) = Index::decode(data) {
        // Um índice aceito precisa ser navegável e se recodificar igual.
        let _ = idx.totals(Index::ROOT);
        assert_eq!(
            Index::decode(&idx.encode()).map(|i| i.len()).ok(),
            Some(idx.len())
        );
    }
    let _ = ida_store::snapshot::decode(data);
});
