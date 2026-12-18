//! Fontes reais do Windows. Arquivos abertos só para leitura; chaves do
//! Registro abertas só com `KEY_READ` (o `ida-policy` recusa direitos de escrita).

use std::io::{self, Read};
use std::path::Path;

use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegEnumKeyExW, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER,
    HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_DWORD, REG_EXPAND_SZ,
    REG_SZ,
};

use crate::{expand, Hive, Sources, View};

/// O computador em que o app roda.
#[derive(Clone, Copy, Debug, Default)]
pub struct System;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Chave aberta para leitura; fechada ao sair do escopo.
struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        // SAFETY: handle obtido de RegOpenKeyExW e fechado uma única vez.
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn open(hive: Hive, view: View, key: &str) -> io::Result<Option<Key>> {
    let root = match hive {
        Hive::LocalMachine => HKEY_LOCAL_MACHINE,
        Hive::CurrentUser => HKEY_CURRENT_USER,
    };
    let wow = match view {
        View::Native => KEY_WOW64_64KEY,
        View::Bits32 => KEY_WOW64_32KEY,
    };
    let name = wide(key);
    let mut h: HKEY = std::ptr::null_mut();
    // SAFETY: nome terminado em zero vivo durante a chamada; saída válida.
    let r = unsafe { RegOpenKeyExW(root, name.as_ptr(), 0, KEY_READ | wow, &mut h) };
    match r {
        ERROR_SUCCESS => Ok(Some(Key(h))),
        ERROR_FILE_NOT_FOUND => Ok(None),
        e => Err(io::Error::from_raw_os_error(e as i32)),
    }
}

/// Lê um valor bruto: (tipo, bytes). `None` se não existir.
fn query(k: &Key, value: &str) -> io::Result<Option<(u32, Vec<u8>)>> {
    let name = wide(value);
    let mut ty = 0u32;
    let mut len = 0u32;
    // SAFETY: primeira chamada só pergunta o tamanho (buffer nulo).
    let r = unsafe {
        RegQueryValueExW(
            k.0,
            name.as_ptr(),
            std::ptr::null(),
            &mut ty,
            std::ptr::null_mut(),
            &mut len,
        )
    };
    if r == ERROR_FILE_NOT_FOUND {
        return Ok(None);
    }
    if r != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(r as i32));
    }
    if len as usize > crate::MAX_FILE {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "valor grande demais",
        ));
    }
    let mut buf = vec![0u8; len as usize];
    // SAFETY: buffer do tamanho informado; `len` é atualizado com o usado.
    let r = unsafe {
        RegQueryValueExW(
            k.0,
            name.as_ptr(),
            std::ptr::null(),
            &mut ty,
            buf.as_mut_ptr(),
            &mut len,
        )
    };
    if r != ERROR_SUCCESS {
        return Err(io::Error::from_raw_os_error(r as i32));
    }
    buf.truncate(len as usize);
    Ok(Some((ty, buf)))
}

impl Sources for System {
    fn read_file(&self, path: &Path, max: usize) -> io::Result<Vec<u8>> {
        let f = std::fs::File::open(path)?;
        let mut out = Vec::new();
        f.take(max as u64 + 1).read_to_end(&mut out)?;
        if out.len() > max {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "arquivo grande demais",
            ));
        }
        Ok(out)
    }

    fn list_dir(&self, path: &Path) -> io::Result<Vec<String>> {
        let rd = match std::fs::read_dir(path) {
            Ok(rd) => rd,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e),
        };
        let mut v = Vec::new();
        for e in rd {
            if let Some(n) = e?.file_name().to_str() {
                v.push(n.to_owned());
            }
        }
        v.sort();
        Ok(v)
    }

    fn reg_subkeys(&self, hive: Hive, view: View, key: &str) -> io::Result<Vec<String>> {
        let Some(k) = open(hive, view, key)? else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        let mut buf = [0u16; 256]; // nomes de chave têm no máximo 255 caracteres
        for i in 0u32.. {
            let mut len = buf.len() as u32;
            // SAFETY: buffer e tamanho coerentes; demais saídas opcionais nulas.
            let r = unsafe {
                RegEnumKeyExW(
                    k.0,
                    i,
                    buf.as_mut_ptr(),
                    &mut len,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                )
            };
            match r {
                ERROR_SUCCESS => out.push(String::from_utf16_lossy(&buf[..len as usize])),
                ERROR_NO_MORE_ITEMS => break,
                e => return Err(io::Error::from_raw_os_error(e as i32)),
            }
            if out.len() > 100_000 {
                break; // proteção
            }
        }
        Ok(out)
    }

    fn reg_string(
        &self,
        hive: Hive,
        view: View,
        key: &str,
        value: &str,
    ) -> io::Result<Option<String>> {
        let Some(k) = open(hive, view, key)? else {
            return Ok(None);
        };
        Ok(match query(&k, value)? {
            Some((ty, b)) if ty == REG_SZ || ty == REG_EXPAND_SZ => {
                let w: Vec<u16> = b
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .take_while(|&c| c != 0)
                    .collect();
                let s = String::from_utf16_lossy(&w);
                Some(if ty == REG_EXPAND_SZ {
                    expand(self, &s)
                } else {
                    s
                })
            }
            _ => None,
        })
    }

    fn reg_u32(&self, hive: Hive, view: View, key: &str, value: &str) -> io::Result<Option<u32>> {
        let Some(k) = open(hive, view, key)? else {
            return Ok(None);
        };
        Ok(match query(&k, value)? {
            Some((ty, b)) if ty == REG_DWORD && b.len() == 4 => {
                Some(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
            }
            _ => None,
        })
    }

    fn env(&self, name: &str) -> Option<String> {
        std::env::var(name).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_real_registry_and_files() {
        let s = System;
        let cv = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";
        let name = s
            .reg_string(Hive::LocalMachine, View::Native, cv, "ProductName")
            .unwrap();
        assert!(name.is_some_and(|n| n.contains("Windows")));
        assert!(!s
            .reg_subkeys(Hive::LocalMachine, View::Native, r"SOFTWARE\Microsoft")
            .unwrap()
            .is_empty());
        assert_eq!(
            s.reg_string(
                Hive::LocalMachine,
                View::Native,
                r"SOFTWARE\ida-nao-existe",
                "x"
            )
            .unwrap(),
            None
        );
        let me = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
        assert!(s.read_file(&me, crate::MAX_FILE).is_ok());
        assert!(s.read_file(&me, 10).is_err(), "limite de tamanho");
        assert!(s
            .list_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
            .unwrap()
            .contains(&"src".into()));
    }

    #[test]
    fn real_context_finds_the_windows_drive_and_profile() {
        let drive = std::env::var("SystemDrive").unwrap();
        let c = crate::context(&System, &format!("{drive}\\"));
        assert!(c.volume_root && c.system_volume);
        let profile = std::env::var("USERPROFILE").unwrap();
        let name = Path::new(&profile).file_name().unwrap().to_str().unwrap();
        // Perfis fora de <sistema>:\Users (raro) ficam sem usuário atual.
        if profile
            .to_ascii_lowercase()
            .starts_with(&format!("{}\\users\\", drive.to_ascii_lowercase()))
        {
            assert_eq!(c.current_user.as_deref(), Some(name));
        }
    }
}
