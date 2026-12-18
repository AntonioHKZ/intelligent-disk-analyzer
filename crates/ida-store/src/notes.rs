//! Anotações do usuário por unidade: "ignorar este item" e notas pessoais.
//! Guardadas pelo caminho (relativo à raiz), para valer nas próximas análises.
//!
//! Arquivo `anotacoes/<volume>.tsv`, texto separado por tabulação:
//! ```text
//! caminho<TAB>ignorado<TAB>nota<TAB>jogo
//! Jogos\Antigo<TAB>1<TAB>backup do save no pendrive<TAB>1
//! ```
//! `jogo` é a confirmação "é um jogo" (`1`), "não é" (`0`) ou nada. Arquivos
//! antigos, sem essa coluna, continuam válidos. Linhas inválidas são ignoradas.

use std::path::PathBuf;

use crate::snapshot::volume_key;
use crate::{DataDir, StoreError};

/// Nota mais longa aceita, em caracteres.
pub const MAX_TEXT: usize = 500;
/// Anotações por unidade.
pub const MAX_NOTES: usize = 10_000;
const HEADER: &str = "caminho\tignorado\tnota\tjogo";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    /// Caminho relativo à raiz, com `\` entre os nomes (ex.: `Jogos\Antigo`).
    pub path: String,
    pub ignored: bool,
    pub text: String,
    /// Confirmação do usuário: é um jogo (`Some(true)`), não é (`Some(false)`).
    pub game: Option<bool>,
}

impl Note {
    /// Sem efeito: nem ignorado, nem nota, nem confirmação.
    pub fn is_empty(&self) -> bool {
        !self.ignored && self.text.is_empty() && self.game.is_none()
    }
}

fn rel(root: &str) -> PathBuf {
    PathBuf::from("anotacoes").join(format!("{}.tsv", volume_key(root)))
}

fn same_path(a: &str, b: &str) -> bool {
    // O Windows não diferencia maiúsculas nos nomes.
    a.len() == b.len() && a.to_lowercase() == b.to_lowercase()
}

/// Caminho aceito: relativo, sem partes vazias, `.`/`..`, tabulação ou quebra de linha.
fn valid_path(p: &str) -> bool {
    !p.is_empty()
        && !p.contains(['\t', '\n', '\r', '/'])
        && p.split('\\')
            .all(|s| !s.is_empty() && s != "." && s != "..")
}

/// Nota numa linha só e no máximo `MAX_TEXT` caracteres.
pub fn clean_text(t: &str) -> String {
    t.replace(['\t', '\n', '\r'], " ")
        .trim()
        .chars()
        .take(MAX_TEXT)
        .collect()
}

pub fn parse(text: &str) -> Vec<Note> {
    let mut out: Vec<Note> = Vec::new();
    for line in text.lines().skip_while(|l| *l == HEADER) {
        // A nota nunca tem tabulação (ver `clean_text`): 3 colunas é o formato
        // antigo; 4, o atual.
        let mut f = line.splitn(4, '\t');
        let (Some(path), Some(flag), text, game) = (
            f.next(),
            f.next(),
            f.next().unwrap_or(""),
            f.next().unwrap_or(""),
        ) else {
            continue;
        };
        let game = match game {
            "1" => Some(true),
            "0" => Some(false),
            "" => None,
            _ => continue,
        };
        let ignored = match flag {
            "1" => true,
            "0" => false,
            _ => continue,
        };
        let n = Note {
            path: path.to_owned(),
            ignored,
            text: clean_text(text),
            game,
        };
        if valid_path(&n.path) && !n.is_empty() && out.len() < MAX_NOTES {
            out.retain(|o| !same_path(&o.path, &n.path)); // a última vale
            out.push(n);
        }
    }
    out
}

pub fn format(notes: &[Note]) -> String {
    let mut s = String::from(HEADER);
    s.push('\n');
    for n in notes {
        s.push_str(&n.path);
        s.push('\t');
        s.push(if n.ignored { '1' } else { '0' });
        s.push('\t');
        s.push_str(&clean_text(&n.text));
        s.push('\t');
        match n.game {
            Some(true) => s.push('1'),
            Some(false) => s.push('0'),
            None => {}
        }
        s.push('\n');
    }
    s
}

/// Anotações da raiz `root` (vazio se não houver).
pub fn load(dir: &DataDir, root: &str) -> Result<Vec<Note>, StoreError> {
    match dir.read(&rel(root)) {
        Ok(b) => Ok(parse(&String::from_utf8_lossy(&b))),
        Err(StoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Grava a anotação de `note.path`, substituindo a anterior; uma anotação
/// vazia remove a do caminho. Devolve a lista gravada.
pub fn set(dir: &DataDir, root: &str, note: Note) -> Result<Vec<Note>, StoreError> {
    if !valid_path(&note.path) {
        return Err(StoreError::Invalid("caminho de anotação inválido".into()));
    }
    let note = Note {
        text: clean_text(&note.text),
        ..note
    };
    let mut v = load(dir, root)?;
    v.retain(|o| !same_path(&o.path, &note.path));
    if !note.is_empty() {
        if v.len() >= MAX_NOTES {
            return Err(StoreError::Invalid("limite de anotações atingido".into()));
        }
        v.push(note);
    }
    dir.write(&rel(root), format(&v).as_bytes())?;
    Ok(v)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(path: &str, ignored: bool, text: &str) -> Note {
        Note {
            path: path.into(),
            ignored,
            text: text.into(),
            game: None,
        }
    }

    #[test]
    fn game_column_and_old_files() {
        let v = vec![
            Note {
                game: Some(true),
                ..n("Jogos\\Indie", false, "")
            },
            Note {
                game: Some(false),
                ..n("Ferramenta", false, "x")
            },
        ];
        assert_eq!(parse(&format(&v)), v);
        // Arquivo antigo (3 colunas, cabeçalho antigo) continua válido.
        let antigo = "caminho\tignorado\tnota\nFotos\t0\tnão mexer\n";
        assert_eq!(parse(antigo), vec![n("Fotos", false, "não mexer")]);
        assert!(parse("A\t0\t\tx\n").is_empty(), "jogo inválido");
        assert!(!Note {
            game: Some(false),
            ..n("A", false, "")
        }
        .is_empty());
    }

    #[test]
    fn round_trip() {
        let v = vec![
            n(r"Jogos\Antigo", true, "save no pendrive"),
            n("Fotos", false, "não mexer"),
        ];
        assert_eq!(parse(&format(&v)), v);
    }

    #[test]
    fn bad_lines_and_duplicates() {
        let t = "caminho\tignorado\tnota\n\
                 A\t1\t\n\
                 B\tx\tnota\n\
                 \t1\tsem caminho\n\
                 ..\\fora\t1\t\n\
                 C/D\t1\t\n\
                 vazio\t0\t\n\
                 a\t0\tsegunda vence\n\
                 so-dois-campos\t1";
        assert_eq!(
            parse(t),
            vec![
                n("a", false, "segunda vence"),
                n("so-dois-campos", true, "")
            ]
        );
    }

    #[test]
    fn text_is_one_short_line() {
        assert_eq!(clean_text("  a\tb\r\nc  "), "a b  c");
        assert_eq!(clean_text(&"x".repeat(MAX_TEXT + 9)).len(), MAX_TEXT);
    }
}
