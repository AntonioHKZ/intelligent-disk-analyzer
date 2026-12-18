//! Parte de um registro válido (nomes, dados não residentes, índice, ADS,
//! reparse) e aplica as mutações da entrada: pares (deslocamento, byte).
//! Alcança caminhos profundos do parser que bytes aleatórios raramente acertam.
#![no_main]

use std::sync::OnceLock;

use ida_ntfs::record::testutil::RecordBuilder;
use ida_ntfs::{decode_runlist, parse_record, unnamed_data_runlist};
use libfuzzer_sys::fuzz_target;

fn template() -> &'static [u8] {
    static T: OnceLock<Vec<u8>> = OnceLock::new();
    T.get_or_init(|| {
        RecordBuilder::new(1024, 0x01)
            .std_info(133_000_000_000_000_000, 0x40000)
            .file_name(5 | (5 << 48), "Relatório.bin", 1)
            .file_name(5 | (5 << 48), "RELATO~1.BIN", 2)
            .nonres(
                0x80,
                "",
                0,
                0,
                10 * 4096,
                40_000,
                None,
                &[0x11, 0x04, 0x10, 0x01, 0x06, 0x00],
            )
            .nonres(
                0x80,
                "$Bad",
                0,
                0,
                1000 * 4096,
                1000 * 4096,
                None,
                &[0x02, 0xE8, 0x03, 0x00],
            )
            .nonres(
                0xA0,
                "$I30",
                0,
                0,
                8192,
                8192,
                None,
                &[0x11, 0x02, 0x40, 0x00],
            )
            .resident_data("Zone.Identifier", b"[ZoneTransfer]")
            .reparse(0xA000_0003)
            .build()
    })
}

fuzz_target!(|data: &[u8]| {
    let mut buf = template().to_vec();
    let (mutacoes, _) = data.as_chunks::<3>();
    for m in mutacoes {
        let off = u16::from_le_bytes([m[0], m[1]]) as usize % buf.len();
        buf[off] = m[2];
    }
    if let Ok(r) = parse_record(&mut buf, 512) {
        let _ = r.allocated_on_disk(4096);
        let _ = r.ads_allocated_on_disk(4096);
        if let Ok(Some(rl)) = unnamed_data_runlist(&buf) {
            let _ = decode_runlist(rl);
        }
    }
});
