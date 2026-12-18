//! Assinatura Ed25519 dos pacotes baixados e o manifesto publicado nas
//! Releases do GitHub (ADR 0005).
//!
//! O que se assina é `CONTEXT` seguido dos bytes exatos do pacote; a chave
//! pública fica embutida aqui e a privada fica fora do repositório. A
//! assinatura é conferida **antes** de o pacote ser lido, no download e a cada
//! carregamento (a pasta de dados é gravável pelo usuário).
//!
//! O manifesto não é assinado: só aponta para o pacote. Tudo o que importa
//! (regras e versão) está dentro do pacote assinado, e quem usa o manifesto
//! confere que a versão do pacote é a que ele anuncia.

use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};

use crate::{parse, Pack, MAX_BYTES};

/// Chave pública das regras (ADR 0008: separada da chave do app e do updater).
pub const PUBLIC_KEY: [u8; 32] = [
    0x3d, 0x2e, 0x5f, 0x33, 0x25, 0x07, 0x4d, 0x0f, 0x4c, 0xf7, 0x1c, 0x3d, 0x4f, 0xff, 0x12, 0xf3,
    0x4f, 0x5b, 0x55, 0xbd, 0x27, 0x4d, 0x47, 0x8b, 0x3a, 0xad, 0x61, 0xfe, 0x70, 0x9d, 0x93, 0xda,
];

/// Prefixo do que é assinado: uma assinatura destas não serve para outro uso.
pub const CONTEXT: &[u8] = b"intelligent-disk-analyzer/regras/v1\n";

/// Maior manifesto aceito.
pub const MAX_MANIFEST: usize = 16 * 1024;

fn message(pack: &[u8]) -> Vec<u8> {
    let mut m = Vec::with_capacity(CONTEXT.len() + pack.len());
    m.extend_from_slice(CONTEXT);
    m.extend_from_slice(pack);
    m
}

/// Assina `pack` com a semente privada (só a ferramenta `ida-regras` usa).
pub fn sign(seed: &[u8; 32], pack: &[u8]) -> [u8; 64] {
    SigningKey::from_bytes(seed).sign(&message(pack)).to_bytes()
}

/// Chave pública da semente.
pub fn public_of(seed: &[u8; 32]) -> [u8; 32] {
    SigningKey::from_bytes(seed).verifying_key().to_bytes()
}

/// Confere a assinatura com `key` e só então lê o pacote.
pub fn verify_with(key: &[u8; 32], pack: &[u8], sig: &[u8; 64]) -> Result<Pack, String> {
    if pack.len() > MAX_BYTES {
        return Err("pacote grande demais".into());
    }
    let key = VerifyingKey::from_bytes(key).map_err(|_| "chave pública inválida")?;
    key.verify_strict(&message(pack), &Signature::from_bytes(sig))
        .map_err(|_| "assinatura não confere")?;
    let text = std::str::from_utf8(pack).map_err(|_| "pacote não é UTF-8")?;
    parse(text)
}

/// Confere com a chave embutida.
pub fn verify(pack: &[u8], sig: &[u8; 64]) -> Result<Pack, String> {
    verify_with(&PUBLIC_KEY, pack, sig)
}

pub fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Hexadecimal com exatamente `N` bytes.
pub fn from_hex<const N: usize>(s: &str) -> Option<[u8; N]> {
    let s = s.trim().as_bytes();
    if s.len() != N * 2 {
        return None;
    }
    let digit = |c: u8| (c as char).to_digit(16).map(|d| d as u8);
    let mut out = [0u8; N];
    for (i, pair) in s.chunks(2).enumerate() {
        out[i] = digit(pair[0])? << 4 | digit(pair[1])?;
    }
    Some(out)
}

/// O que o manifesto público anuncia.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub version: u32,
    /// Nome do arquivo do pacote, na mesma pasta do manifesto.
    pub file: String,
    pub size: usize,
    pub signature: [u8; 64],
}

/// Nome do arquivo do pacote de uma versão.
pub fn file_name(version: u32) -> String {
    format!("regras-{version}.toml")
}

/// Lê o manifesto. O nome do pacote precisa ser `regras-<versão>.toml`, para
/// que o manifesto nunca leve o app a outro endereço.
pub fn parse_manifest(bytes: &[u8]) -> Result<Manifest, String> {
    if bytes.len() > MAX_MANIFEST {
        return Err("manifesto grande demais".into());
    }
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    let v: serde_json::Value =
        serde_json::from_slice(bytes).map_err(|_| "manifesto não é JSON válido")?;
    let o = v.as_object().ok_or("manifesto não é um objeto")?;
    let int = |k: &str| o.get(k).and_then(|x| x.as_u64());
    if int("formato") != Some(1) {
        return Err("formato de manifesto desconhecido".into());
    }
    let version = int("versao")
        .and_then(|x| u32::try_from(x).ok())
        .filter(|&x| x > 0)
        .ok_or("manifesto sem versão")?;
    let file = o
        .get("pacote")
        .and_then(|x| x.as_str())
        .ok_or("manifesto sem pacote")?;
    if file != file_name(version) {
        return Err("nome do pacote não corresponde à versão".into());
    }
    let size = int("tamanho")
        .and_then(|x| usize::try_from(x).ok())
        .filter(|&x| x > 0 && x <= MAX_BYTES)
        .ok_or("tamanho do pacote inválido")?;
    let signature = o
        .get("assinatura")
        .and_then(|x| x.as_str())
        .and_then(from_hex::<64>)
        .ok_or("assinatura inválida no manifesto")?;
    Ok(Manifest {
        version,
        file: file.to_owned(),
        size,
        signature,
    })
}

/// O manifesto em JSON (para a ferramenta de publicação).
pub fn manifest_json(m: &Manifest) -> String {
    format!(
        "{{\n  \"formato\": 1,\n  \"versao\": {},\n  \"pacote\": \"{}\",\n  \"tamanho\": {},\n  \"assinatura\": \"{}\"\n}}\n",
        m.version,
        m.file,
        m.size,
        to_hex(&m.signature)
    )
}

/// Confere um pacote baixado contra o manifesto e a chave: assinatura,
/// tamanho e versão anunciada.
pub fn check_download(key: &[u8; 32], m: &Manifest, pack: &[u8]) -> Result<Pack, String> {
    if pack.len() != m.size {
        return Err("tamanho do pacote diferente do anunciado".into());
    }
    let p = verify_with(key, pack, &m.signature)?;
    if p.version != m.version {
        return Err("versão do pacote diferente da anunciada".into());
    }
    Ok(p)
}
