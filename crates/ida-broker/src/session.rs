//! Lado do núcleo: cria o pipe da sessão, inicia o auxiliar e faz pedidos.

use std::fmt;
use std::io;
use std::path::Path;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use ida_index::{Index, SnapshotError};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree, HANDLE};
use windows_sys::Win32::Foundation::{ERROR_CANCELLED, WAIT_OBJECT_0};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::Cryptography::{
    BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TokenUser, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY,
    TOKEN_USER,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetProcessId, OpenProcessToken, TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{ShellExecuteExW, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW};

use crate::guarded::{Pipe, NAME_PREFIX};
use crate::protocol::{
    read_frame, same_secret, write_frame, Counters, ErrorCode, ProtocolError, ToBroker, ToCore,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);
/// Uma leitura da MFT de um volume grande num HD pode levar minutos.
const REQUEST_TIMEOUT_MS: u32 = 10 * 60 * 1000;

#[derive(Debug)]
pub enum BrokerError {
    Io(io::Error),
    Protocol(ProtocolError),
    /// O canal foi recusado por uma verificação de segurança ou o auxiliar não conectou.
    Refused(&'static str),
    /// O auxiliar respondeu com erro.
    Remote {
        code: ErrorCode,
        message: String,
    },
    /// O índice recebido não é válido.
    Index(SnapshotError),
    /// O executável do auxiliar não passou nas verificações antes de elevar.
    Untrusted(crate::trust::TrustError),
}

impl fmt::Display for BrokerError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BrokerError::Io(e) => write!(f, "erro de E/S com o auxiliar: {e}"),
            BrokerError::Protocol(e) => write!(f, "protocolo: {e}"),
            BrokerError::Refused(m) => write!(f, "auxiliar recusado: {m}"),
            BrokerError::Remote { message, .. } => write!(f, "o auxiliar respondeu: {message}"),
            BrokerError::Index(e) => write!(f, "índice recebido inválido: {e}"),
            BrokerError::Untrusted(e) => write!(f, "elevação recusada: {e}"),
        }
    }
}

impl std::error::Error for BrokerError {}

impl From<io::Error> for BrokerError {
    fn from(e: io::Error) -> Self {
        BrokerError::Io(e)
    }
}

/// Resultado de `LerUsn`: posição atual do diário e alterações consolidadas.
pub struct UsnResult {
    pub journal_id: u64,
    pub first_usn: i64,
    pub next_usn: i64,
    pub changes: Vec<crate::protocol::Change>,
}

/// Resultado de `LerMft`.
pub struct MftResult {
    pub index: Index,
    pub filesystem: Option<String>,
    pub elapsed: Duration,
    pub counters: Counters,
}

pub(crate) fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub(crate) fn unhex16(s: &str) -> Option<[u8; 16]> {
    if s.len() != 32 {
        return None;
    }
    let mut out = [0u8; 16];
    for (i, o) in out.iter_mut().enumerate() {
        *o = u8::from_str_radix(s.get(2 * i..2 * i + 2)?, 16).ok()?;
    }
    Some(out)
}

fn random16() -> io::Result<[u8; 16]> {
    let mut b = [0u8; 16];
    // SAFETY: buffer local com o tamanho informado; gerador padrão do sistema.
    let st = unsafe {
        BCryptGenRandom(
            std::ptr::null_mut(),
            b.as_mut_ptr(),
            16,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    if st != 0 {
        return Err(io::Error::other("gerador aleatório do sistema falhou"));
    }
    Ok(b)
}

/// SID do usuário do processo, em texto (`S-1-5-21-...`).
fn user_sid() -> io::Result<String> {
    // SAFETY: token do próprio processo, aberto para consulta e fechado; o
    // buffer tem o tamanho pedido pelo sistema; a string do SID é liberada.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut len = 0u32;
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
        let mut buf = vec![0u64; (len as usize).div_ceil(8)];
        let ok = GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as *mut _, len, &mut len);
        CloseHandle(token);
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s: *mut u16 = std::ptr::null_mut();
        if ConvertSidToStringSidW(tu.User.Sid, &mut s) == 0 {
            return Err(io::Error::last_os_error());
        }
        let n = (0..).take_while(|&i| *s.add(i) != 0).count();
        let out = String::from_utf16_lossy(std::slice::from_raw_parts(s, n));
        LocalFree(s as *mut _);
        Ok(out)
    }
}

/// Este processo roda com token elevado (administrador)?
pub fn is_elevated() -> bool {
    use windows_sys::Win32::Security::{TokenElevation, TOKEN_ELEVATION};
    // SAFETY: token do próprio processo, aberto só para consulta e fechado;
    // a saída tem o tamanho informado.
    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut e = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut e as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut len,
        );
        CloseHandle(token);
        ok != 0 && e.TokenIsElevated != 0
    }
}

/// Cria o pipe com DACL que só permite o usuário da sessão e administradores.
/// Estes porque um usuário comum autoriza o UAC com a senha de outra conta, e o
/// auxiliar roda nela; para um programa não elevado, o grupo só serve para negar.
fn create_pipe(name: &str) -> io::Result<Pipe> {
    let sddl: Vec<u16> = format!("D:P(A;;GA;;;{})(A;;GA;;;BA)", user_sid()?)
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: SDDL terminada em zero; o descritor é liberado após criar o pipe.
    unsafe {
        let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let r = Pipe::create(name, &sa);
        LocalFree(sd as *mut _);
        r
    }
}

/// Processo do auxiliar: iniciado normalmente ou elevado pelo UAC.
enum Proc {
    Std(Child),
    Elevated { h: HANDLE, pid: u32 },
}

impl Proc {
    fn id(&self) -> u32 {
        match self {
            Proc::Std(c) => c.id(),
            Proc::Elevated { pid, .. } => *pid,
        }
    }

    fn exited(&mut self) -> io::Result<bool> {
        match self {
            Proc::Std(c) => Ok(c.try_wait()?.is_some()),
            // SAFETY: handle de processo válido enquanto `Proc` existir.
            Proc::Elevated { h, .. } => Ok(unsafe { WaitForSingleObject(*h, 0) } == WAIT_OBJECT_0),
        }
    }

    fn kill(&mut self) {
        match self {
            Proc::Std(c) => {
                let _ = c.kill();
                let _ = c.wait();
            }
            // SAFETY: handle de processo válido; só encerra o auxiliar que iniciamos.
            Proc::Elevated { h, .. } => unsafe {
                TerminateProcess(*h, 1);
                WaitForSingleObject(*h, 5_000);
            },
        }
    }
}

impl Drop for Proc {
    fn drop(&mut self) {
        if let Proc::Elevated { h, .. } = self {
            // SAFETY: handle devolvido por ShellExecuteExW, fechado uma única vez.
            unsafe { CloseHandle(*h) };
        }
    }
}

/// Inicia `exe` elevado (UAC). Os argumentos são só hexadecimais e números.
fn spawn_elevated(exe: &Path, args: &str) -> Result<Proc, BrokerError> {
    use std::os::windows::ffi::OsStrExt;
    let file: Vec<u16> = exe.as_os_str().encode_wide().chain([0]).collect();
    let params: Vec<u16> = args.encode_utf16().chain([0]).collect();
    let verb: Vec<u16> = "runas".encode_utf16().chain([0]).collect();
    // SAFETY: estrutura zerada com o tamanho preenchido; strings terminadas em
    // zero vivas durante a chamada; o handle devolvido passa a ser do `Proc`.
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = 0; // SW_HIDE
        if ShellExecuteExW(&mut info) == 0 {
            let e = io::Error::last_os_error();
            return Err(if e.raw_os_error() == Some(ERROR_CANCELLED as i32) {
                BrokerError::Refused("o usuário não autorizou a elevação")
            } else {
                BrokerError::Io(e)
            });
        }
        if info.hProcess.is_null() {
            return Err(BrokerError::Refused("o auxiliar não foi iniciado"));
        }
        Ok(Proc::Elevated {
            h: info.hProcess,
            pid: GetProcessId(info.hProcess),
        })
    }
}

/// Sessão com um auxiliar em execução.
pub struct Session {
    pipe: Pipe,
    child: Option<Proc>,
}

impl Session {
    /// Inicia o auxiliar com o mesmo nível de privilégio do núcleo (testes,
    /// CI, ou quando o núcleo já está elevado).
    pub fn start_same_privilege(exe: &Path) -> Result<Session, BrokerError> {
        Self::start(|args| Ok(Proc::Std(Command::new(exe).args(args.split(' ')).spawn()?)))
    }

    /// Inicia o auxiliar elevado, pelo UAC, depois de conferir que o
    /// executável e as pastas acima dele só podem ser alterados por
    /// administradores (ADR 0004). Se a verificação falhar, o UAC nem aparece.
    pub fn start_elevated(exe: &Path) -> Result<Session, BrokerError> {
        let real = crate::trust::check_executable(exe).map_err(BrokerError::Untrusted)?;
        Self::start(|args| spawn_elevated(&real, args))
    }

    fn start(
        launch: impl FnOnce(&str) -> Result<Proc, BrokerError>,
    ) -> Result<Session, BrokerError> {
        let secret = random16()?;
        let name = format!("{NAME_PREFIX}{}", hex(&random16()?));
        let mut pipe = create_pipe(&name)?;
        let args = format!(
            "--pipe {name} --segredo {} --pid {}",
            hex(&secret),
            std::process::id()
        );
        let mut child = launch(&args)?;
        let fail = |child: &mut Proc, why| {
            child.kill();
            Err(BrokerError::Refused(why))
        };
        let start = Instant::now();
        loop {
            if pipe.accept(250)? {
                break;
            }
            if child.exited()? {
                return fail(&mut child, "o auxiliar terminou antes de conectar");
            }
            if start.elapsed() > CONNECT_TIMEOUT {
                return fail(&mut child, "o auxiliar não conectou a tempo");
            }
        }
        // Quem conectou tem de ser o processo que iniciamos.
        if pipe.client_pid().ok() != Some(child.id()) {
            return fail(&mut child, "outro processo conectou ao pipe");
        }
        pipe.timeout_ms = 30_000;
        let hello = read_frame(&mut pipe)?;
        match ToCore::decode(&hello) {
            Ok(ToCore::Hello { secret: s }) if same_secret(&s, &secret) => {}
            _ => return fail(&mut child, "o segredo da sessão não confere"),
        }
        pipe.timeout_ms = REQUEST_TIMEOUT_MS;
        Ok(Session {
            pipe,
            child: Some(child),
        })
    }

    fn request(&mut self, m: &ToBroker) -> Result<ToCore, BrokerError> {
        write_frame(&mut self.pipe, &m.encode())?;
        let body = read_frame(&mut self.pipe)?;
        ToCore::decode(&body).map_err(BrokerError::Protocol)
    }

    /// Lê a MFT da unidade `volume` (letra A–Z) pelo auxiliar.
    pub fn read_mft(&mut self, volume: char) -> Result<MftResult, BrokerError> {
        let volume = volume.to_ascii_uppercase();
        if !volume.is_ascii_uppercase() {
            return Err(BrokerError::Protocol(ProtocolError::Invalid(
                "unidade precisa ser uma letra A-Z",
            )));
        }
        match self.request(&ToBroker::ReadMft { volume })? {
            ToCore::Mft {
                filesystem,
                elapsed_ms,
                counters,
                index,
            } => Ok(MftResult {
                index: Index::decode(&index).map_err(BrokerError::Index)?,
                filesystem,
                elapsed: Duration::from_millis(elapsed_ms),
                counters,
            }),
            ToCore::Error { code, message } => Err(BrokerError::Remote { code, message }),
            _ => Err(BrokerError::Protocol(ProtocolError::Invalid(
                "resposta inesperada",
            ))),
        }
    }

    /// Alterações na unidade desde a posição salva do diário. `Remote { Stale }`
    /// significa que o diário não cobre mais o intervalo: analise de novo.
    pub fn read_usn(
        &mut self,
        volume: char,
        journal_id: u64,
        next_usn: i64,
    ) -> Result<UsnResult, BrokerError> {
        let volume = volume.to_ascii_uppercase();
        if !volume.is_ascii_uppercase() {
            return Err(BrokerError::Protocol(ProtocolError::Invalid(
                "unidade precisa ser uma letra A-Z",
            )));
        }
        match self.request(&ToBroker::ReadUsn {
            volume,
            journal_id,
            next_usn,
        })? {
            ToCore::Usn {
                journal_id,
                first_usn,
                next_usn,
                changes,
            } => Ok(UsnResult {
                journal_id,
                first_usn,
                next_usn,
                changes,
            }),
            ToCore::Error { code, message } => Err(BrokerError::Remote { code, message }),
            _ => Err(BrokerError::Protocol(ProtocolError::Invalid(
                "resposta inesperada",
            ))),
        }
    }

    /// Limpa o repositório de componentes do Windows pelo auxiliar elevado.
    /// Devolve se o Windows pede reiniciar. Pode levar muitos minutos.
    pub fn clean_components(&mut self) -> Result<bool, BrokerError> {
        let antes = self.pipe.timeout_ms;
        self.pipe.timeout_ms = 2 * 60 * 60 * 1000;
        let r = self.request(&ToBroker::CleanComponents);
        self.pipe.timeout_ms = antes;
        match r? {
            ToCore::Cleaned { restart } => Ok(restart),
            ToCore::Error { code, message } => Err(BrokerError::Remote { code, message }),
            _ => Err(BrokerError::Protocol(ProtocolError::Invalid(
                "resposta inesperada",
            ))),
        }
    }

    /// Encerra o auxiliar. Também acontece ao descartar a sessão.
    pub fn close(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        self.pipe.timeout_ms = 2_000;
        let _ = write_frame(&mut self.pipe, &ToBroker::Bye.encode());
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            if let Ok(true) = child.exited() {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        child.kill();
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.shutdown();
    }
}
