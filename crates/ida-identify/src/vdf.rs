//! Intérprete do formato de texto do Steam (VDF / KeyValues), usado em
//! `libraryfolders.vdf` e `appmanifest_*.acf`. Pequeno, sem `unsafe`, com
//! limites de profundidade e de quantidade, e alvo de fuzzing.
//!
//! ```text
//! "AppState"
//! {
//!     "appid"    "730"
//!     "name"     "Jogo"
//! }
//! ```

/// Maior aninhamento aceito.
pub const MAX_DEPTH: usize = 64;
/// Mais pares chave-valor aceitos num arquivo.
pub const MAX_ENTRIES: usize = 1_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Vdf {
    Text(String),
    Block(Vec<(String, Vdf)>),
}

impl Vdf {
    /// Primeiro valor da chave `key` (sem diferenciar maiúsculas).
    pub fn get(&self, key: &str) -> Option<&Vdf> {
        match self {
            Vdf::Block(v) => v
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, x)| x),
            Vdf::Text(_) => None,
        }
    }

    pub fn text(&self, key: &str) -> Option<&str> {
        match self.get(key)? {
            Vdf::Text(t) => Some(t),
            Vdf::Block(_) => None,
        }
    }

    /// Pares de um bloco (vazio para texto).
    pub fn entries(&self) -> &[(String, Vdf)] {
        match self {
            Vdf::Block(v) => v,
            Vdf::Text(_) => &[],
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Fim do texto no meio de uma cadeia ou bloco.
    Truncated,
    /// Caractere ou estrutura inesperada, na posição dada.
    Unexpected(usize),
    TooDeep,
    TooMany,
}

struct Parser<'a> {
    s: &'a [u8],
    i: usize,
    entries: usize,
}

enum Tok {
    Str(String),
    Open,
    Close,
    End,
}

impl Parser<'_> {
    fn skip(&mut self) {
        loop {
            while self.i < self.s.len() && self.s[self.i].is_ascii_whitespace() {
                self.i += 1;
            }
            // Comentários de linha (`// ...`).
            if self.s[self.i..].starts_with(b"//") {
                while self.i < self.s.len() && self.s[self.i] != b'\n' {
                    self.i += 1;
                }
                continue;
            }
            // Condicionais do KeyValues (`[$WIN32]`) são ignoradas.
            if self.i < self.s.len() && self.s[self.i] == b'[' {
                while self.i < self.s.len() && self.s[self.i] != b']' {
                    self.i += 1;
                }
                self.i = (self.i + 1).min(self.s.len());
                continue;
            }
            return;
        }
    }

    fn token(&mut self) -> Result<Tok, Error> {
        self.skip();
        let Some(&c) = self.s.get(self.i) else {
            return Ok(Tok::End);
        };
        match c {
            b'{' => {
                self.i += 1;
                Ok(Tok::Open)
            }
            b'}' => {
                self.i += 1;
                Ok(Tok::Close)
            }
            b'"' => {
                self.i += 1;
                let mut out = Vec::new();
                loop {
                    let &b = self.s.get(self.i).ok_or(Error::Truncated)?;
                    self.i += 1;
                    match b {
                        b'"' => break,
                        b'\\' => {
                            let &e = self.s.get(self.i).ok_or(Error::Truncated)?;
                            self.i += 1;
                            out.push(match e {
                                b'n' => b'\n',
                                b't' => b'\t',
                                other => other, // \\ e \" viram o próprio caractere
                            });
                        }
                        _ => out.push(b),
                    }
                }
                Ok(Tok::Str(String::from_utf8_lossy(&out).into_owned()))
            }
            _ => {
                // Palavra sem aspas, até espaço, aspas ou chave.
                let start = self.i;
                while self.i < self.s.len()
                    && !self.s[self.i].is_ascii_whitespace()
                    && !matches!(self.s[self.i], b'"' | b'{' | b'}')
                {
                    self.i += 1;
                }
                if self.i == start {
                    return Err(Error::Unexpected(start));
                }
                Ok(Tok::Str(
                    String::from_utf8_lossy(&self.s[start..self.i]).into_owned(),
                ))
            }
        }
    }

    /// Lê pares até `}` (se `inner`) ou o fim do texto.
    fn block(&mut self, depth: usize, inner: bool) -> Result<Vec<(String, Vdf)>, Error> {
        if depth > MAX_DEPTH {
            return Err(Error::TooDeep);
        }
        let mut out = Vec::new();
        loop {
            let pos = self.i;
            let key = match self.token()? {
                Tok::Str(k) => k,
                Tok::Close if inner => return Ok(out),
                Tok::End if !inner => return Ok(out),
                Tok::End => return Err(Error::Truncated),
                _ => return Err(Error::Unexpected(pos)),
            };
            self.entries += 1;
            if self.entries > MAX_ENTRIES {
                return Err(Error::TooMany);
            }
            let pos = self.i;
            let value = match self.token()? {
                Tok::Str(v) => Vdf::Text(v),
                Tok::Open => Vdf::Block(self.block(depth + 1, true)?),
                Tok::End => return Err(Error::Truncated),
                Tok::Close => return Err(Error::Unexpected(pos)),
            };
            out.push((key, value));
        }
    }
}

/// Interpreta um arquivo VDF inteiro (um ou mais pares no nível de cima).
pub fn parse(bytes: &[u8]) -> Result<Vdf, Error> {
    // BOM do UTF-8, se houver.
    let s = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let mut p = Parser {
        s,
        i: 0,
        entries: 0,
    };
    Ok(Vdf::Block(p.block(0, false)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LIB: &str = r#""libraryfolders"
{
	"0"
	{
		"path"		"D:\\steam"
		"label"		""
		"apps"
		{
			"228980"		"297734953"
			"431960"		"1234"
		}
	}
	"1"
	{
		"path"		"C:\\SteamLibrary"
		"apps" { "230410" "99" }
	}
}
"#;

    #[test]
    fn library_folders() {
        let v = parse(LIB.as_bytes()).unwrap();
        let lf = v.get("LibraryFolders").unwrap();
        assert_eq!(lf.entries().len(), 2);
        assert_eq!(lf.get("0").unwrap().text("path"), Some(r"D:\steam"));
        assert_eq!(lf.get("1").unwrap().text("path"), Some(r"C:\SteamLibrary"));
        let apps = lf.get("0").unwrap().get("apps").unwrap();
        assert_eq!(apps.entries().len(), 2);
        assert_eq!(apps.text("431960"), Some("1234"));
    }

    #[test]
    fn escapes_comments_and_bare_words() {
        let v = parse(b"\xEF\xBB\xBF// comentario\n\"a\" \"x\\\"y\\\\z\\n\"\nb [$WIN32] { c 1 }")
            .unwrap();
        assert_eq!(v.text("a"), Some("x\"y\\z\n"));
        assert_eq!(v.get("b").unwrap().text("c"), Some("1"));
    }

    #[test]
    fn bad_input_is_an_error_not_a_panic() {
        for bad in [
            &b"\"a\""[..],
            b"\"a\" {",
            b"\"a\" \"sem fim",
            b"\"a\" }",
            b"}",
            b"\"a\" \"b\\",
            b"{",
        ] {
            assert!(parse(bad).is_err(), "{:?}", String::from_utf8_lossy(bad));
        }
        let deep = "\"a\" {".repeat(MAX_DEPTH + 2);
        assert_eq!(parse(deep.as_bytes()), Err(Error::TooDeep));
        assert_eq!(parse(b"").unwrap(), Vdf::Block(vec![]));
    }
}
