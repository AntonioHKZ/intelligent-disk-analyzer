//! As únicas chamadas de escrita do app até a Fase 5 (ADR 0010).
//!
//! Nada aqui valida caminhos: quem chama é `DataDir`, que já recusou destinos
//! fora da pasta de dados. O teste de `ida-policy` falha se uma API de escrita
//! aparecer em qualquer outro arquivo deste crate.

use std::fs;
use std::io::{self, Write};
use std::path::Path;

/// Cria a pasta (e as intermediárias). Usado só para a raiz e subpastas já validadas.
pub(crate) fn create_dir(p: &Path) -> io::Result<()> {
    fs::create_dir_all(p)
}

/// Grava `bytes` em `dest` de forma atômica: arquivo temporário na mesma
/// pasta, gravado e sincronizado, depois trocado pelo destino.
pub(crate) fn write_atomic(tmp: &Path, dest: &Path, bytes: &[u8]) -> io::Result<()> {
    let result = (|| {
        let mut f = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(tmp)?;
        f.write_all(bytes)?;
        f.sync_all()?;
        drop(f);
        fs::rename(tmp, dest)
    })();
    if result.is_err() {
        // Não deixa o temporário para trás.
        let _ = fs::remove_file(tmp);
    }
    result
}

/// Apaga um arquivo dentro da pasta de dados.
pub(crate) fn erase(p: &Path) -> io::Result<()> {
    fs::remove_file(p)
}
