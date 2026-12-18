//! Executor das operações aprovadas (Fase 5, ADR 0015). Por enquanto, uma só:
//! **mover um item para a Lixeira**.
//!
//! O executor não confia em quem o chama. Antes de cada item, ele confere de
//! novo, com o próprio código:
//! - o caminho é absoluto, curto o bastante, sem curingas e fora da lista de
//!   lugares que ele nunca toca;
//! - nenhuma pasta do caminho é junção ou link, e elas ficam **travadas** (abertas
//!   sem permitir exclusão nem renomeação) até o fim da operação;
//! - o item é o mesmo da simulação (identificador do arquivo, tipo e, para
//!   arquivos, tamanho e data);
//! - não é da nuvem, não está em uso e cabe na Lixeira da unidade.
//!
//! A gravação em si mora em `src/guarded.rs` (o `ida-policy` confere).

#[cfg(windows)]
mod guarded;

/// O que a simulação viu, e que precisa continuar igual.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Expect {
    pub dir: bool,
    /// Identificador do arquivo no volume (número de série do volume e índice).
    pub file_id: u128,
    /// Tamanho e última modificação (só conferidos para arquivos).
    pub size: u64,
    pub modified: u64,
    /// Espaço lógico total (para pastas, o conteúdo): para caber na Lixeira.
    pub total: u64,
}

/// Por que um item não foi movido. Nenhum destes casos apaga nada.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    /// Caminho que o executor nunca aceita (raiz, Windows, perfil, curingas...).
    Refused(String),
    TooLong,
    NotFound,
    /// Mudou desde a simulação.
    Changed(String),
    /// Junção ou link no caminho, ou o Windows abriu outro lugar.
    Detour(String),
    Cloud,
    InUse(String),
    /// A Lixeira apagaria de vez (configurada assim, ou pequena demais).
    Bin(String),
    /// A operação do Windows falhou ou foi cancelada.
    Failed(String),
    /// Precisa do programa aberto como administrador.
    NeedsAdmin,
}

impl std::fmt::Display for Skip {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Skip::Refused(m) => write!(f, "recusado: {m}"),
            Skip::TooLong => write!(f, "caminho com 260 caracteres ou mais: a Lixeira do Windows não aceita por este caminho"),
            Skip::NotFound => write!(f, "não existe mais"),
            Skip::Changed(m) => write!(f, "mudou desde a simulação: {m}"),
            Skip::Detour(m) => write!(f, "desvio no caminho: {m}"),
            Skip::Cloud => write!(f, "arquivo da nuvem"),
            Skip::InUse(m) => write!(f, "em uso: {m}"),
            Skip::Bin(m) => write!(f, "Lixeira: {m}"),
            Skip::Failed(m) => write!(f, "o Windows não concluiu: {m}"),
            Skip::NeedsAdmin => write!(f, "precisa abrir o programa como administrador"),
        }
    }
}

/// Menor caminho que `SHFileOperationW` não aceita.
pub const MAX_PATH: usize = 260;

/// Confere o caminho só pelo texto (sem tocar no disco).
pub fn check_path(path: &str) -> Result<(), Skip> {
    let b = path.as_bytes();
    if b.len() < 4 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Err(Skip::Refused(
            "o caminho precisa ser absoluto (X:\\...)".into(),
        ));
    }
    if path.encode_utf16().count() >= MAX_PATH {
        return Err(Skip::TooLong);
    }
    if path.contains(['*', '?', '"', '<', '>', '|', '/']) || path[2..].contains(':') {
        return Err(Skip::Refused(
            "caracteres que o Windows trataria como curinga ou fluxo".into(),
        ));
    }
    let parts: Vec<&str> = path[3..].split('\\').collect();
    if parts
        .iter()
        .any(|p| p.is_empty() || *p == "." || *p == "..")
    {
        return Err(Skip::Refused(
            "caminho com partes vazias, '.' ou '..'".into(),
        ));
    }
    // A Lixeira do Windows abriria "Docs." como "Docs": outro item.
    if parts.iter().any(|p| p.ends_with(['.', ' '])) {
        return Err(Skip::Refused("nome terminado em ponto ou espaço".into()));
    }
    let low: Vec<String> = parts.iter().map(|p| p.to_lowercase()).collect();
    let first = low[0].as_str();
    // Lugares que o executor nunca toca, seja o que for que o núcleo decidiu.
    let never_inside = [
        "windows",
        "program files",
        "program files (x86)",
        "programdata\\microsoft",
        "$recycle.bin",
        "system volume information",
        "recovery",
        "boot",
        "$windows.~bt",
        "$windows.~ws",
    ];
    let joined = low.join("\\");
    if never_inside
        .iter()
        .any(|n| joined == *n || joined.starts_with(&format!("{n}\\")))
    {
        return Err(Skip::Refused("pasta do Windows ou de programas".into()));
    }
    let never_itself = [
        "programdata",
        "users",
        "pagefile.sys",
        "hiberfil.sys",
        "swapfile.sys",
        "bootmgr",
    ];
    if low.len() == 1 && never_itself.contains(&first) {
        return Err(Skip::Refused("item da raiz da unidade".into()));
    }
    if first == "users" && low.len() == 2 {
        return Err(Skip::Refused("pasta de perfil de usuário inteira".into()));
    }
    if first == "users"
        && low.len() == 3
        && [
            "appdata",
            "ntuser.dat",
            "ntuser.dat.log1",
            "ntuser.dat.log2",
        ]
        .contains(&low[2].as_str())
    {
        return Err(Skip::Refused("dados do perfil do Windows".into()));
    }
    Ok(())
}

/// O executor nunca toca a pasta do próprio programa (nem os dados dele).
fn not_the_program(path: &str) -> Result<(), Skip> {
    let Some(pasta) = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|p| p.to_string_lossy().to_lowercase()))
    else {
        return Ok(());
    };
    let p = path.to_lowercase();
    if p == pasta || p.starts_with(&format!("{pasta}\\")) || pasta.starts_with(&format!("{p}\\")) {
        return Err(Skip::Refused(
            "pasta do próprio Intelligent Disk Analyzer".into(),
        ));
    }
    Ok(())
}

/// Move `path` para a Lixeira, depois de conferir tudo de novo (ver o topo).
pub fn recycle(path: &str, expect: &Expect) -> Result<(), Skip> {
    check_path(path)?;
    not_the_program(path)?;
    #[cfg(windows)]
    {
        guarded::recycle(path, expect)
    }
    #[cfg(not(windows))]
    {
        let _ = expect;
        Err(Skip::Failed("só no Windows".into()))
    }
}

/// O que o executor veria agora para `path` (só leitura). `total` é o espaço
/// lógico do item (para pastas, o conteúdo), que a análise conhece.
pub fn identity(path: &str, total: u64) -> Result<Expect, Skip> {
    check_path(path)?;
    #[cfg(windows)]
    {
        guarded::identity(path, total)
    }
    #[cfg(not(windows))]
    {
        let _ = total;
        Err(Skip::Failed("só no Windows".into()))
    }
}

/// Lixeira de uma unidade agora: (bytes, itens). Só leitura.
pub fn recycle_bin(drive: char) -> Option<(u64, u64)> {
    let d = drive.to_ascii_uppercase();
    if !d.is_ascii_uppercase() {
        return None;
    }
    #[cfg(windows)]
    {
        guarded::recycle_bin(d)
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Esvazia a Lixeira de uma unidade (não tem volta: a interface confirma
/// antes). Devolve quanto saiu, medido pela própria Lixeira.
pub fn empty_recycle_bin(drive: char) -> Result<u64, Skip> {
    let d = drive.to_ascii_uppercase();
    if !d.is_ascii_uppercase() {
        return Err(Skip::Refused("unidade inválida".into()));
    }
    #[cfg(windows)]
    {
        guarded::empty_recycle_bin(d)
    }
    #[cfg(not(windows))]
    {
        Err(Skip::Failed("só no Windows".into()))
    }
}

/// O processo atual tem o token elevado (administrador)?
pub fn is_elevated() -> bool {
    #[cfg(windows)]
    {
        guarded::is_elevated()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

/// Inicia o instalador de uma versão nova (ADR 0017), se o arquivo for
/// exatamente o anunciado. O Windows pede administrador.
pub fn start_installer(path: &str, sha256: &[u8; 32]) -> Result<(), Skip> {
    #[cfg(windows)]
    {
        guarded::start_installer(path, sha256)
    }
    #[cfg(not(windows))]
    {
        let _ = (path, sha256);
        Err(Skip::Failed("só no Windows".into()))
    }
}

/// Resultado da limpeza do repositório de componentes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DismOutcome {
    /// O Windows pede reiniciar para terminar (código 3010).
    pub restart: bool,
}

/// `DISM /Online /Cleanup-Image /StartComponentCleanup` (sem `/ResetBase`:
/// as atualizações instaladas continuam desinstaláveis). Só elevado; o
/// `Dism.exe` vem da pasta de sistema, nunca do PATH. Demora minutos.
pub fn clean_component_store() -> Result<DismOutcome, Skip> {
    #[cfg(windows)]
    {
        guarded::clean_component_store()
    }
    #[cfg(not(windows))]
    {
        Err(Skip::Failed("só no Windows".into()))
    }
}

/// Andamento da cópia verificada, lido pela interface.
#[derive(Debug, Default)]
pub struct CopyProgress {
    pub total: std::sync::atomic::AtomicU64,
    pub done: std::sync::atomic::AtomicU64,
    pub files: std::sync::atomic::AtomicU64,
}

/// Cópia pronta e conferida.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    pub files: u64,
    pub bytes: u64,
}

/// Copia a pasta `src` para `dest` (em outra unidade) e confere cada arquivo
/// por SHA-256 (ADR 0016). A origem não é tocada: quem a manda para a
/// Lixeira, depois, é [`recycle`]. Se algo falha ou é cancelado, o que esta
/// cópia criou no destino é apagado (só isso).
pub fn copy_verified(
    src: &str,
    dest: &str,
    expect: &Expect,
    cancel: &std::sync::atomic::AtomicBool,
    progress: &CopyProgress,
) -> Result<Copied, Skip> {
    check_path(src)?;
    check_path(dest)?;
    not_the_program(src)?;
    not_the_program(dest)?;
    if src.as_bytes()[0].eq_ignore_ascii_case(&dest.as_bytes()[0]) {
        return Err(Skip::Refused("o destino está na mesma unidade".into()));
    }
    let (s, d) = (src.to_lowercase(), dest.to_lowercase());
    if d.starts_with(&format!("{s}\\")) || s.starts_with(&format!("{d}\\")) {
        return Err(Skip::Refused("origem e destino um dentro do outro".into()));
    }
    #[cfg(windows)]
    {
        guarded::copy_verified(src, dest, expect, cancel, progress)
    }
    #[cfg(not(windows))]
    {
        let _ = (expect, cancel, progress);
        Err(Skip::Failed("só no Windows".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_the_executor_never_accepts() {
        for p in [
            "C:",
            "C:\\",
            "relativo\\a",
            "\\\\?\\C:\\a",
            "\\\\servidor\\share\\a",
            "C:\\Windows",
            "C:\\windows\\Temp\\x",
            "C:\\Program Files\\App",
            "C:\\Program Files (x86)",
            "C:\\ProgramData",
            "C:\\ProgramData\\Microsoft\\x",
            "C:\\$Recycle.Bin\\S-1",
            "C:\\System Volume Information",
            "C:\\Users",
            "C:\\Users\\ana",
            "C:\\Users\\ana\\AppData",
            "C:\\Users\\ana\\NTUSER.DAT",
            "C:\\pagefile.sys",
            "C:\\a\\*.tmp",
            "C:\\a\\b?.txt",
            "C:\\a\\b:fluxo",
            "C:\\a\\..\\Windows",
            "C:\\a\\\\b",
            "C:\\a/b",
            "C:\\a\\Docs.\\x",
            "C:\\a\\x ",
            "C:\\windows.\\x",
        ] {
            assert!(check_path(p).is_err(), "{p}");
        }
        assert_eq!(
            check_path(&format!("C:\\{}", "a".repeat(300))),
            Err(Skip::TooLong)
        );
        for p in [
            "C:\\Users\\ana\\Downloads\\a.iso",
            "C:\\Users\\ana\\AppData\\Local\\NVIDIA\\DXCache",
            "D:\\Jogos\\velho",
            "C:\\ProgramData\\Package Cache\\x",
            "C:\\Windows.old",
        ] {
            assert_eq!(check_path(p), Ok(()), "{p}");
        }
    }
}
