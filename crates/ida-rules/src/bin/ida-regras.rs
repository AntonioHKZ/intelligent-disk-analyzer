//! Ferramenta de publicação dos pacotes de regras (ADR 0005). Só escreve na
//! saída padrão, nunca em arquivos (política somente leitura):
//!
//! ```text
//! ida-regras chave                       semente privada nova (hex), guarde FORA do repositório
//! ida-regras publica <chave>             chave pública da semente, para `sign::PUBLIC_KEY`
//! ida-regras assinar <chave> <pacote>    valida, assina e imprime o manifesto.json
//! ida-regras conferir <manifesto> <pacote>  confere com a chave embutida no app
//! ida-regras app-conferir <anúncio>         confere o anúncio de versão e mostra o que ele diz
//! ```
//!
//! Publicação: o pacote sobe com o nome `regras-<versao>.toml` e o manifesto
//! como `manifesto.json` na Release `regras` do repositório.

use std::process::ExitCode;

use ida_rules::release::{self, Release, Version};
use ida_rules::sign::{self, Manifest};

fn seed(path: &str) -> Result<[u8; 32], String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
    let text = text.trim_start_matches('\u{feff}');
    sign::from_hex::<32>(text).ok_or("a chave precisa ter 64 dígitos hexadecimais".into())
}

#[cfg(windows)]
fn random() -> Result<[u8; 32], String> {
    use windows_sys::Win32::Security::Cryptography::{
        BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
    };
    let mut b = [0u8; 32];
    // SAFETY: buffer válido de 32 bytes; algoritmo nulo com a flag do sistema.
    let st = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            b.as_mut_ptr(),
            b.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if st != 0 {
        return Err(format!("BCryptGenRandom falhou ({st:#x})"));
    }
    Ok(b)
}

#[cfg(not(windows))]
fn random() -> Result<[u8; 32], String> {
    use std::io::Read;
    let mut b = [0u8; 32];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut b))
        .map_err(|e| e.to_string())?;
    Ok(b)
}

fn run(args: &[String]) -> Result<String, String> {
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["chave"] => Ok(sign::to_hex(&random()?)),
        ["publica", k] => Ok(sign::to_hex(&sign::public_of(&seed(k)?))),
        ["assinar", k, p] => {
            let s = seed(k)?;
            if sign::public_of(&s) != sign::PUBLIC_KEY {
                return Err("esta chave não é a que o app conhece (sign::PUBLIC_KEY)".into());
            }
            let bytes = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
            let text = std::str::from_utf8(&bytes).map_err(|_| "o pacote não é UTF-8")?;
            let pack = ida_rules::parse(text)?;
            let m = Manifest {
                version: pack.version,
                file: sign::file_name(pack.version),
                size: bytes.len(),
                signature: sign::sign(&s, &bytes),
            };
            sign::check_download(&sign::PUBLIC_KEY, &m, &bytes)?;
            eprintln!(
                "pacote \"{}\" versão {}, {} regras; suba-o como {}",
                pack.name,
                pack.version,
                pack.rules.len(),
                m.file
            );
            Ok(sign::manifest_json(&m))
        }
        ["conferir", m, p] => {
            let m = std::fs::read(m).map_err(|e| format!("{m}: {e}"))?;
            let m = sign::parse_manifest(&m)?;
            let bytes = std::fs::read(p).map_err(|e| format!("{p}: {e}"))?;
            let pack = sign::check_download(&sign::PUBLIC_KEY, &m, &bytes)?;
            Ok(format!(
                "ok: versão {}, {} regras",
                pack.version,
                pack.rules.len()
            ))
        }
        ["app-assinar", k, v, size, sha, notes] => {
            let s = seed(k)?;
            if sign::public_of(&s) != release::PUBLIC_KEY {
                return Err("esta chave não é a que o app conhece (release::PUBLIC_KEY)".into());
            }
            let r = Release {
                version: Version::parse(v).ok_or("versão: use a.b.c ou a.b.c-beta.n")?,
                size: size.parse().map_err(|_| "tamanho inválido")?,
                sha256: sign::from_hex(sha).ok_or("SHA-256 inválido")?,
                notes: std::fs::read_to_string(notes).map_err(|e| format!("{notes}: {e}"))?,
            };
            let out = release::announce(&s, &r);
            release::parse_announcement(&release::PUBLIC_KEY, out.as_bytes())?;
            eprintln!("versão {}; suba o instalador como {}", r.version, r.file_name());
            Ok(out)
        }
        ["app-conferir", a] => {
            let a = std::fs::read(a).map_err(|e| format!("{a}: {e}"))?;
            let r = release::parse_announcement(&release::PUBLIC_KEY, &a)?;
            Ok(format!(
                "ok: versão {}, {} bytes, sha256 {}, nome {}",
                r.version,
                r.size,
                sign::to_hex(&r.sha256),
                r.file_name()
            ))
        }
        _ => Err(
            "uso: ida-regras chave | publica <chave> | assinar <chave> <pacote> | conferir <manifesto> <pacote> | app-assinar <chave> <versão> <tamanho> <sha256> <arquivo de notas> | app-conferir <anúncio>"
                .into(),
        ),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}
