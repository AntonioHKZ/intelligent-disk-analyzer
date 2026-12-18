//! Leitura de uma MFT fragmentada num volume NTFS de verdade (ADR 0007).
//! `.github/volumes.ps1` cria o disco virtual no CI (`IDA_TESTE_MFT_LETRA`); o
//! teste o enche e abre buracos, para a MFT crescer em pedaços espalhados.
#![cfg(windows)]

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use ida_index::{Index, NodeId};
use ida_scan::{scan, Backend, ScanControl, ScanOptions, ScanOutcome};

const PEQUENOS: usize = 60_000;

/// Nome e tamanho lógico de cada filho da pasta `nome` da raiz.
fn filhos(idx: &Index, nome: &str) -> BTreeMap<String, u64> {
    let p: NodeId = idx.find_child(Index::ROOT, nome).unwrap();
    idx.children(p)
        .map(|c| (idx.name(c).to_string(), idx.totals(c).logical))
        .collect()
}

fn ler(raiz: &str, b: Backend) -> ScanOutcome {
    scan(
        Path::new(raiz),
        b,
        &ScanOptions::default(),
        &ScanControl::default(),
    )
    .unwrap()
}

#[test]
#[ignore = "precisa do disco virtual de .github/volumes.ps1"]
fn fragmented_mft_is_read_whole() {
    let letra = std::env::var("IDA_TESTE_MFT_LETRA").unwrap();
    let raiz = format!(r"{letra}:\");
    let (grandes, pequenos) = (format!("{raiz}grandes"), format!("{raiz}pequenos"));
    std::fs::create_dir(&grandes).unwrap();
    std::fs::create_dir(&pequenos).unwrap();

    // Enche o volume (até a zona reservada para a MFT) e apaga um sim, um não.
    let bloco = vec![7u8; 64 * 1024];
    let mut n = 0;
    while std::fs::write(format!(r"{grandes}\{n:05}"), &bloco).is_ok() {
        n += 1;
    }
    for i in (0..=n).step_by(2) {
        let _ = std::fs::remove_file(format!(r"{grandes}\{i:05}"));
    }
    // Cada arquivo residente ocupa só um registro de 1 KB na MFT.
    for i in 0..PEQUENOS {
        std::fs::write(format!(r"{pequenos}\{i:05}"), &bloco[..i % 200]).unwrap();
    }
    let ok = Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            &format!("Write-VolumeCache {letra}"),
        ])
        .status()
        .unwrap();
    assert!(ok.success());

    // Quantos pedaços a MFT tem, segundo o próprio Windows.
    let o = Command::new("fsutil")
        .args(["file", "queryExtents", &format!("{raiz}$MFT")])
        .output()
        .unwrap();
    let texto = String::from_utf8_lossy(&o.stdout).into_owned();
    let pedacos = texto.lines().filter(|l| l.contains("LCN")).count();
    println!("MFT em {pedacos} pedaços ({n} arquivos grandes criados)");
    assert!(pedacos >= 20, "a MFT não fragmentou:\n{texto}");

    let m = ler(&raiz, Backend::Mft);
    let a = ler(&raiz, Backend::WinApi);
    assert_eq!(m.counters.corrupt_records, 0);
    assert_eq!(m.index.stats().orphans, 0);
    let p = filhos(&m.index, "pequenos");
    assert_eq!(p.len(), PEQUENOS);
    for i in 0..PEQUENOS {
        assert_eq!(p[&format!("{i:05}")], (i % 200) as u64, "{i}");
    }
    assert_eq!(p, filhos(&a.index, "pequenos"));
    assert_eq!(filhos(&m.index, "grandes"), filhos(&a.index, "grandes"));
}
