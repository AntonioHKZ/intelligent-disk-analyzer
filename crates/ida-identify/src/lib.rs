//! Provedores (ADR 0013): leem launchers, o Registro e pacotes e produzem
//! alegações para o `ida-classify`. Só leitura, sempre pela interface
//! [`Sources`], que os testes trocam por [`Memory`]; assim cada provedor é
//! testado no CI sem o launcher instalado.

use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};

use ida_classify::builtin::Context;

pub mod claims;
pub mod engines;
pub mod gamebar;
pub mod games;
pub mod mods;
pub mod programs;
pub mod saves;
#[cfg(windows)]
mod system;
pub mod vdf;
#[cfg(windows)]
pub use system::System;

/// Ramo do Registro.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Hive {
    LocalMachine,
    CurrentUser,
}

/// Visão do Registro: a nativa (64 bits) ou a de programas de 32 bits
/// (`WOW6432Node`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum View {
    Native,
    Bits32,
}

/// Maior arquivo de configuração que um provedor lê.
pub const MAX_FILE: usize = 16 * 1024 * 1024;

/// O que os provedores podem consultar. Nada aqui altera o sistema.
pub trait Sources {
    /// Conteúdo de um arquivo, recusando os maiores que `max` bytes.
    fn read_file(&self, path: &Path, max: usize) -> io::Result<Vec<u8>>;
    /// Nomes dos itens de uma pasta (vazia se ela não existir).
    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>>;
    /// Subchaves de uma chave (vazia se ela não existir).
    fn reg_subkeys(&self, hive: Hive, view: View, key: &str) -> io::Result<Vec<String>>;
    /// Valor de texto (`REG_SZ`, ou `REG_EXPAND_SZ` já expandido).
    fn reg_string(
        &self,
        hive: Hive,
        view: View,
        key: &str,
        value: &str,
    ) -> io::Result<Option<String>>;
    /// Valor numérico (`REG_DWORD`).
    fn reg_u32(&self, hive: Hive, view: View, key: &str, value: &str) -> io::Result<Option<u32>>;
    /// Variável de ambiente.
    fn env(&self, name: &str) -> Option<String>;
}

/// Só letras e números, em minúsculas: "Node.js" e "nodejs" viram "nodejs".
pub fn key_of(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Expande `%VAR%` com as variáveis de `src` (as desconhecidas ficam como estão).
pub fn expand(src: &dyn Sources, s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    while let Some(a) = rest.find('%') {
        out.push_str(&rest[..a]);
        let after = &rest[a + 1..];
        match after.find('%') {
            Some(b) if b > 0 => {
                let name = &after[..b];
                match src.env(name) {
                    Some(v) => out.push_str(&v),
                    None => {
                        out.push('%');
                        out.push_str(name);
                        out.push('%');
                    }
                }
                rest = &after[b + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// Contexto da raiz analisada: se é a raiz de uma unidade, se é a do Windows
/// e qual é a pasta do perfil do usuário atual.
pub fn context(src: &dyn Sources, root: &str) -> Context {
    let drive = |s: &str| {
        let mut c = s.chars();
        match (c.next(), c.next()) {
            (Some(l), Some(':')) if l.is_ascii_alphabetic() => Some(l.to_ascii_uppercase()),
            _ => None,
        }
    };
    let rest = root.get(2..).unwrap_or("");
    let volume_root = drive(root).is_some() && rest.trim_matches(['\\', '/']).is_empty();
    let system = src
        .env("SystemDrive")
        .or_else(|| src.env("SystemRoot"))
        .and_then(|s| drive(&s));
    let profile = src.env("USERPROFILE").unwrap_or_default();
    // Só vale um perfil em <unidade do sistema>:\Users\<nome>. Separado à mão:
    // o caminho é do Windows mesmo quando os testes rodam em outro sistema.
    let parts: Vec<&str> = profile
        .split(['\\', '/'])
        .filter(|p| !p.is_empty())
        .collect();
    let current_user = match parts.as_slice() {
        [d, users, name]
            if drive(d).is_some() && drive(d) == system && users.eq_ignore_ascii_case("Users") =>
        {
            Some((*name).to_owned())
        }
        _ => None,
    };
    Context {
        volume_root,
        system_volume: volume_root && drive(root).is_some() && drive(root) == system,
        current_user,
    }
}

/// Fontes em memória, para testes. Caminhos e chaves sem diferenciar
/// maiúsculas, como no Windows.
#[derive(Clone, Debug, Default)]
pub struct Memory {
    files: HashMap<String, Vec<u8>>,
    /// Grafia original de cada caminho (o Windows preserva maiúsculas).
    file_names: HashMap<String, String>,
    keys: HashMap<(Hive, View, String), HashMap<String, Value>>,
    /// Grafia original do último nome de cada chave (o Registro preserva).
    spelled: HashMap<(Hive, View, String), String>,
    vars: HashMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    Text(String),
    Number(u32),
}

fn norm_path(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}

fn norm_key(k: &str) -> String {
    k.trim_matches('\\').to_lowercase()
}

impl Memory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn file(mut self, path: &str, bytes: impl Into<Vec<u8>>) -> Self {
        let k = norm_path(Path::new(path));
        let original = path.replace('/', "\\").trim_end_matches('\\').to_owned();
        self.file_names.insert(k.clone(), original);
        self.files.insert(k, bytes.into());
        self
    }

    /// Cria a chave (e as de cima) com os valores dados.
    pub fn key(mut self, hive: Hive, view: View, key: &str, values: &[(&str, Value)]) -> Self {
        let k = norm_key(key);
        let original: Vec<&str> = key.trim_matches('\\').split('\\').collect();
        let mut parts: Vec<&str> = k.split('\\').collect();
        while !parts.is_empty() {
            let id = (hive, view, parts.join("\\"));
            self.spelled
                .entry(id.clone())
                .or_insert_with(|| original[parts.len() - 1].to_owned());
            self.keys.entry(id).or_default();
            parts.pop();
        }
        let e = self.keys.entry((hive, view, k)).or_default();
        for (n, v) in values {
            e.insert(n.to_lowercase(), v.clone());
        }
        self
    }

    pub fn var(mut self, name: &str, value: &str) -> Self {
        self.vars.insert(name.to_lowercase(), value.to_owned());
        self
    }

    fn value(&self, hive: Hive, view: View, key: &str, value: &str) -> Option<&Value> {
        self.keys
            .get(&(hive, view, norm_key(key)))?
            .get(&value.to_lowercase())
    }
}

impl Sources for Memory {
    fn read_file(&self, path: &Path, max: usize) -> io::Result<Vec<u8>> {
        let b = self
            .files
            .get(&norm_path(path))
            .ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
        if b.len() > max {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "arquivo grande demais",
            ));
        }
        Ok(b.clone())
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        let base = format!("{}\\", norm_path(path));
        let depth = base.matches('\\').count();
        let mut v: Vec<String> = self
            .files
            .keys()
            .filter(|k| k.starts_with(&base))
            .filter_map(|k| self.file_names[k].split('\\').nth(depth).map(str::to_owned))
            .collect();
        v.sort();
        v.dedup();
        Ok(v)
    }

    fn reg_subkeys(&self, hive: Hive, view: View, key: &str) -> io::Result<Vec<String>> {
        let base = norm_key(key);
        let mut v: Vec<String> = self
            .keys
            .keys()
            .filter(|(h, w, _)| *h == hive && *w == view)
            .filter(|(_, _, k)| {
                k.strip_prefix(&base)
                    .and_then(|r| r.strip_prefix('\\'))
                    .is_some_and(|r| !r.contains('\\'))
            })
            .map(|id| self.spelled[id].clone())
            .collect();
        v.sort();
        Ok(v)
    }

    fn reg_string(
        &self,
        hive: Hive,
        view: View,
        key: &str,
        value: &str,
    ) -> io::Result<Option<String>> {
        Ok(match self.value(hive, view, key, value) {
            Some(Value::Text(t)) => Some(expand(self, t)),
            _ => None,
        })
    }

    fn reg_u32(&self, hive: Hive, view: View, key: &str, value: &str) -> io::Result<Option<u32>> {
        Ok(match self.value(hive, view, key, value) {
            Some(Value::Number(n)) => Some(*n),
            _ => None,
        })
    }

    fn env(&self, name: &str) -> Option<String> {
        self.vars.get(&name.to_lowercase()).cloned()
    }
}

/// Caminho de uma pasta a partir de um texto lido de manifesto ou Registro:
/// precisa ser absoluto e local (`X:\...`), sem `..`.
pub fn local_dir(s: &str) -> Option<PathBuf> {
    let s = s.trim().trim_matches('"').replace('/', "\\");
    let b = s.as_bytes();
    let absolute = b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\';
    if !absolute || s.split('\\').any(|p| p == "..") {
        return None;
    }
    // Letra da unidade em maiúscula ("d:/steam" do Registro vira "D:\\steam").
    let s = s[..1].to_ascii_uppercase() + &s[1..];
    Some(PathBuf::from(
        s.trim_end_matches('\\').to_owned() + if s.len() == 3 { "\\" } else { "" },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn memory_sources_behave_like_windows() {
        let m = Memory::new()
            .file(r"C:\Steam\steamapps\libraryfolders.vdf", "x")
            .file(r"C:\Steam\steamapps\appmanifest_1.acf", "y")
            .key(
                Hive::CurrentUser,
                View::Native,
                r"Software\Valve\Steam",
                &[("SteamPath", Value::Text("%BASE%/steam".into()))],
            )
            .var("BASE", "d:");
        assert_eq!(
            m.list_dir(Path::new(r"c:\steam\STEAMAPPS")).unwrap(),
            ["appmanifest_1.acf", "libraryfolders.vdf"]
        );
        assert!(m
            .read_file(Path::new(r"C:\Steam\steamapps\appmanifest_1.acf"), 0)
            .is_err());
        assert_eq!(
            m.reg_subkeys(Hive::CurrentUser, View::Native, r"software\valve")
                .unwrap(),
            ["Steam"]
        );
        assert_eq!(
            m.reg_string(
                Hive::CurrentUser,
                View::Native,
                r"SOFTWARE\Valve\Steam",
                "steampath"
            )
            .unwrap()
            .as_deref(),
            Some("d:/steam")
        );
        assert_eq!(
            m.reg_string(
                Hive::LocalMachine,
                View::Native,
                r"Software\Valve\Steam",
                "SteamPath"
            )
            .unwrap(),
            None
        );
    }

    #[test]
    fn expansion_keeps_unknown_variables() {
        let m = Memory::new().var("ProgramData", r"C:\ProgramData");
        assert_eq!(expand(&m, r"%ProgramData%\Epic"), r"C:\ProgramData\Epic");
        assert_eq!(expand(&m, "%NADA%\\x 100%"), "%NADA%\\x 100%");
    }

    #[test]
    fn context_of_the_scanned_root() {
        let m = Memory::new()
            .var("SystemDrive", "C:")
            .var("USERPROFILE", r"C:\Users\Ana");
        let c = context(&m, r"C:\");
        assert!(c.volume_root && c.system_volume);
        assert_eq!(c.current_user.as_deref(), Some("Ana"));
        let d = context(&m, "D:");
        assert!(d.volume_root && !d.system_volume);
        assert!(!context(&m, r"C:\Jogos").volume_root);
        let estranho = Memory::new()
            .var("SystemDrive", "C:")
            .var("USERPROFILE", r"D:\Perfis\Ana");
        assert_eq!(context(&estranho, r"C:\").current_user, None);
    }

    #[test]
    fn only_local_absolute_dirs() {
        assert_eq!(
            local_dir(r#""D:\Jogos\X\""#),
            Some(PathBuf::from(r"D:\Jogos\X"))
        );
        assert_eq!(local_dir("d:/steam"), Some(PathBuf::from(r"D:\steam")));
        assert_eq!(local_dir(r"C:\"), Some(PathBuf::from(r"C:\")));
        assert_eq!(local_dir(r"\\servidor\jogos"), None);
        assert_eq!(local_dir(r"Jogos\X"), None);
        assert_eq!(local_dir(r"C:\Jogos\..\Windows"), None);
    }
}
