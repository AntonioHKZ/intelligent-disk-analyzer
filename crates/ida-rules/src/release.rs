//! Anúncio de versão do próprio programa (ADR 0017): assinado **inteiro**, com
//! uma chave separada da das regras. Dele saem a versão, o tamanho e o SHA-256
//! do instalador; quem executa o instalador confere os dois últimos.
//!
//! ```json
//! { "anuncio": "{\"formato\":1,\"versao\":\"0.1.0-beta.2\",...}", "assinatura": "<hex>" }
//! ```
//! O texto assinado vai como cadeia, para a assinatura cobrir os bytes exatos e
//! ser conferida antes de interpretá-los.

use std::fmt;

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

use crate::sign::{from_hex, to_hex};

/// Chave pública da atualização do programa.
pub const PUBLIC_KEY: [u8; 32] = [
    0x16, 0xef, 0xd2, 0x2e, 0x19, 0xb4, 0x5a, 0x79, 0xfc, 0xd8, 0xb9, 0x82, 0x99, 0x48, 0x2c, 0x6e,
    0x23, 0x18, 0x34, 0x5d, 0x5a, 0x78, 0x3d, 0xf0, 0xeb, 0x78, 0x7a, 0x3f, 0x6e, 0xfd, 0xe0, 0xc7,
];
/// Prefixo do que é assinado: a assinatura não serve para outro uso.
pub const CONTEXT: &[u8] = b"intelligent-disk-analyzer/app/v1\n";
pub const MAX_ANNOUNCEMENT: usize = 64 * 1024;
/// Maior instalador aceito.
pub const MAX_INSTALLER: u64 = 100 * 1024 * 1024;
const MAX_NOTES: usize = 4000;

/// `a.b.c` ou `a.b.c-beta.n`; a beta vem antes da versão final.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub beta: Option<u32>,
}

impl Version {
    pub fn parse(s: &str) -> Option<Version> {
        let (base, beta) = match s.split_once('-') {
            Some((b, pre)) => (b, Some(number(pre.strip_prefix("beta.")?)?)),
            None => (s, None),
        };
        let mut p = base.split('.').map(number);
        let v = Version {
            major: p.next()??,
            minor: p.next()??,
            patch: p.next()??,
            beta,
        };
        p.next().is_none().then_some(v)
    }

    fn key(&self) -> (u32, u32, u32, u64) {
        let beta = self.beta.map_or(u64::MAX, u64::from);
        (self.major, self.minor, self.patch, beta)
    }
}

/// Só dígitos, sem zero à esquerda (cada versão tem uma única escrita).
fn number(s: &str) -> Option<u32> {
    let ok = s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'));
    ok.then(|| s.parse().ok()).flatten()
}

impl PartialOrd for Version {
    fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(o))
    }
}
impl Ord for Version {
    fn cmp(&self, o: &Self) -> std::cmp::Ordering {
        self.key().cmp(&o.key())
    }
}
impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        self.beta.map_or(Ok(()), |b| write!(f, "-beta.{b}"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Release {
    pub version: Version,
    pub size: u64,
    pub sha256: [u8; 32],
    /// Novidades, texto puro.
    pub notes: String,
}

impl Release {
    /// Nome do instalador, ao lado do anúncio. Vem da versão, não do anúncio.
    pub fn file_name(&self) -> String {
        format!("IDA-{}-instalador.exe", self.version)
    }
}

fn message(text: &str) -> Vec<u8> {
    [CONTEXT, text.as_bytes()].concat()
}

/// Monta o anúncio assinado (só a ferramenta de publicação usa).
pub fn announce(seed: &[u8; 32], r: &Release) -> String {
    let text = serde_json::json!({
        "formato": 1,
        "versao": r.version.to_string(),
        "tamanho": r.size,
        "sha256": to_hex(&r.sha256),
        "notas": r.notes,
    })
    .to_string();
    let sig = SigningKey::from_bytes(seed).sign(&message(&text));
    let v = serde_json::json!({ "anuncio": text, "assinatura": to_hex(&sig.to_bytes()) });
    format!("{v:#}")
}

/// Confere a assinatura com `key` e só então lê o anúncio.
pub fn parse_announcement(key: &[u8; 32], bytes: &[u8]) -> Result<Release, String> {
    if bytes.len() > MAX_ANNOUNCEMENT {
        return Err("anúncio grande demais".into());
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let outer: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| "anúncio não é JSON válido")?;
    let text = outer["anuncio"].as_str().ok_or("anúncio sem conteúdo")?;
    let sig = outer["assinatura"]
        .as_str()
        .and_then(from_hex::<64>)
        .ok_or("anúncio sem assinatura")?;
    VerifyingKey::from_bytes(key)
        .map_err(|_| "chave pública inválida")?
        .verify_strict(&message(text), &Signature::from_bytes(&sig))
        .map_err(|_| "a assinatura do anúncio não confere")?;

    let v: serde_json::Value = serde_json::from_str(text).map_err(|_| "anúncio inválido")?;
    if v["formato"].as_u64() != Some(1) {
        return Err("formato de anúncio desconhecido".into());
    }
    Ok(Release {
        version: v["versao"]
            .as_str()
            .and_then(Version::parse)
            .ok_or("versão inválida no anúncio")?,
        size: v["tamanho"]
            .as_u64()
            .filter(|&t| t > 0 && t <= MAX_INSTALLER)
            .ok_or("tamanho inválido no anúncio")?,
        sha256: v["sha256"]
            .as_str()
            .and_then(from_hex::<32>)
            .ok_or("resumo inválido no anúncio")?,
        notes: v["notas"]
            .as_str()
            .unwrap_or("")
            .chars()
            .filter(|c| !c.is_control() || *c == '\n')
            .take(MAX_NOTES)
            .collect(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEED: [u8; 32] = [7; 32];

    fn release() -> Release {
        Release {
            version: Version::parse("0.1.0-beta.2").unwrap(),
            size: 5,
            sha256: [9; 32],
            notes: "Linha 1\n\"aspas\"".into(),
        }
    }
    fn key() -> [u8; 32] {
        crate::sign::public_of(&SEED)
    }

    #[test]
    fn versions_have_one_spelling_and_order() {
        let v = |s| Version::parse(s).unwrap();
        let order = [
            "0.1.0-beta.1",
            "0.1.0-beta.2",
            "0.1.0-beta.10",
            "0.1.0",
            "0.1.1-beta.1",
            "0.2.0",
            "1.0.0",
        ];
        assert!(order.windows(2).all(|w| v(w[0]) < v(w[1])));
        assert!(order.iter().all(|s| v(s).to_string() == **s));
        for bad in [
            "",
            "1",
            "1.2",
            "1.2.3.4",
            "01.2.3",
            "1.2.3-rc.1",
            "1.2.3-beta",
            "1.2.3-beta.",
            "+1.2.3",
            "1.2.3-beta.1/../x",
            "1.2.99999999999",
        ] {
            assert!(Version::parse(bad).is_none(), "{bad}");
        }
        // A versão deste programa precisa ser comparável.
        assert!(Version::parse(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[test]
    fn announcement_round_trips_and_names_come_from_the_version() {
        let r = release();
        let a = announce(&SEED, &r);
        assert_eq!(parse_announcement(&key(), a.as_bytes()), Ok(r.clone()));
        assert_eq!(r.file_name(), "IDA-0.1.0-beta.2-instalador.exe");
    }

    #[test]
    fn tampering_is_refused() {
        let a = announce(&SEED, &release());
        for (from, to) in [
            ("beta.2", "beta.3"),
            ("0909", "0908"),
            (r"\n", " "),
            (":5,", ":6,"),
        ] {
            assert!(a.contains(from), "{from}");
            let t = a.replacen(from, to, 1);
            assert!(parse_announcement(&key(), t.as_bytes()).is_err(), "{from}");
        }
        assert!(parse_announcement(&PUBLIC_KEY, a.as_bytes()).is_err());
        assert!(parse_announcement(&key(), b"{}").is_err());
        assert!(parse_announcement(&key(), &vec![b' '; MAX_ANNOUNCEMENT + 1]).is_err());
        // Assinatura certa, conteúdo fora dos limites.
        for bad in [
            Release {
                size: 0,
                ..release()
            },
            Release {
                size: MAX_INSTALLER + 1,
                ..release()
            },
        ] {
            assert!(parse_announcement(&key(), announce(&SEED, &bad).as_bytes()).is_err());
        }
        // A chave das regras e a do programa são diferentes.
        assert_ne!(PUBLIC_KEY, crate::sign::PUBLIC_KEY);
    }
}
