//! Única E/S com escrita do `ida-broker`: o pipe nomeado da sessão (ADR 0011).
//!
//! Só aceita nomes `ida-broker-<32 hex>` dentro de `\\.\pipe\`: nenhuma função
//! daqui consegue abrir ou criar um arquivo em disco. O `ida-policy` só aceita
//! neste arquivo as APIs de escrita de pipe.

use std::io::{self, Read, Write};

use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED,
    GENERIC_READ, GENERIC_WRITE, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_FLAG_FIRST_PIPE_INSTANCE, FILE_FLAG_OVERLAPPED,
    OPEN_EXISTING, PIPE_ACCESS_DUPLEX, SECURITY_IDENTIFICATION, SECURITY_SQOS_PRESENT,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, GetNamedPipeServerProcessId,
    PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

pub(crate) const NAME_PREFIX: &str = "ida-broker-";

/// `\\.\pipe\ida-broker-<32 hex>` em UTF-16, ou erro se o nome não for desse formato.
fn pipe_path(name: &str) -> io::Result<Vec<u16>> {
    let ok = name
        .strip_prefix(NAME_PREFIX)
        .is_some_and(|h| h.len() == 32 && h.bytes().all(|b| b.is_ascii_hexdigit()));
    if !ok {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "nome de pipe inválido",
        ));
    }
    Ok(format!(r"\\.\pipe\{name}")
        .encode_utf16()
        .chain([0])
        .collect())
}

pub(crate) struct Pipe {
    h: HANDLE,
    ev: HANDLE,
    /// Tempo-limite de cada leitura ou escrita, em ms.
    pub timeout_ms: u32,
}

// SAFETY: os handles são do kernel e podem ser usados de qualquer thread;
// a estrutura não é compartilhada sem `&mut`.
unsafe impl Send for Pipe {}

fn event() -> io::Result<HANDLE> {
    // SAFETY: evento anônimo de reinício manual, sem atributos.
    let ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if ev.is_null() {
        Err(io::Error::last_os_error())
    } else {
        Ok(ev)
    }
}

impl Pipe {
    /// Cria a única instância do pipe (lado do núcleo), com a DACL dada.
    pub(crate) fn create(name: &str, sa: &SECURITY_ATTRIBUTES) -> io::Result<Pipe> {
        let path = pipe_path(name)?;
        let ev = event()?;
        // SAFETY: caminho terminado em zero; atributos de segurança válidos pelo chamador.
        let h = unsafe {
            CreateNamedPipeW(
                path.as_ptr(),
                PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE | FILE_FLAG_OVERLAPPED,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                64 * 1024,
                64 * 1024,
                0,
                sa,
            )
        };
        if h == INVALID_HANDLE_VALUE {
            let e = io::Error::last_os_error();
            // SAFETY: evento criado acima.
            unsafe { CloseHandle(ev) };
            return Err(e);
        }
        Ok(Pipe {
            h,
            ev,
            timeout_ms: 60_000,
        })
    }

    /// Abre o pipe como cliente (lado do auxiliar).
    pub(crate) fn open(name: &str) -> io::Result<Pipe> {
        let path = pipe_path(name)?;
        let ev = event()?;
        // SAFETY: caminho terminado em zero; o nome já foi validado como pipe.
        let h = unsafe {
            CreateFileW(
                path.as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                0,
                std::ptr::null(),
                OPEN_EXISTING,
                // O auxiliar é administrador e o servidor, não: quem está do
                // outro lado pode saber quem somos, nunca agir em nosso nome.
                FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION,
                std::ptr::null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            let e = io::Error::last_os_error();
            // SAFETY: evento criado acima.
            unsafe { CloseHandle(ev) };
            return Err(e);
        }
        Ok(Pipe {
            h,
            ev,
            timeout_ms: 60_000,
        })
    }

    /// Espera um cliente por até `ms`. `Ok(false)` se o tempo acabou.
    pub(crate) fn accept(&self, ms: u32) -> io::Result<bool> {
        // SAFETY: OVERLAPPED zerado com o evento da instância; o resultado é
        // aguardado (ou cancelado) antes de a estrutura sair do escopo.
        unsafe {
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = self.ev;
            ResetEvent(self.ev);
            if ConnectNamedPipe(self.h, &mut ov) != 0 {
                return Ok(true);
            }
            match GetLastError() {
                ERROR_PIPE_CONNECTED => return Ok(true),
                ERROR_IO_PENDING => {}
                e => return Err(io::Error::from_raw_os_error(e as i32)),
            }
            if WaitForSingleObject(self.ev, ms) == WAIT_OBJECT_0 {
                let mut n = 0;
                if GetOverlappedResult(self.h, &ov, &mut n, 0) == 0 {
                    return Err(io::Error::last_os_error());
                }
                return Ok(true);
            }
            CancelIoEx(self.h, &ov);
            let mut n = 0;
            GetOverlappedResult(self.h, &ov, &mut n, 1);
            Ok(false)
        }
    }

    pub(crate) fn server_pid(&self) -> io::Result<u32> {
        let mut pid = 0;
        // SAFETY: handle de pipe válido; saída em variável local.
        if unsafe { GetNamedPipeServerProcessId(self.h, &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pid)
    }

    pub(crate) fn client_pid(&self) -> io::Result<u32> {
        let mut pid = 0;
        // SAFETY: handle de pipe válido; saída em variável local.
        if unsafe { GetNamedPipeClientProcessId(self.h, &mut pid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(pid)
    }

    /// Uma leitura ou escrita sobreposta, com tempo-limite.
    fn transfer(&self, buf: *mut u8, len: usize, write: bool) -> io::Result<usize> {
        let len = len.min(u32::MAX as usize) as u32;
        // SAFETY: `buf` aponta para `len` bytes válidos durante toda a operação,
        // que termina (ou é cancelada e drenada) antes do retorno.
        unsafe {
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = self.ev;
            ResetEvent(self.ev);
            let ok = if write {
                WriteFile(self.h, buf, len, std::ptr::null_mut(), &mut ov)
            } else {
                ReadFile(self.h, buf, len, std::ptr::null_mut(), &mut ov)
            };
            if ok == 0 {
                match GetLastError() {
                    ERROR_IO_PENDING => {
                        if WaitForSingleObject(self.ev, self.timeout_ms) != WAIT_OBJECT_0 {
                            CancelIoEx(self.h, &ov);
                            let mut n = 0;
                            GetOverlappedResult(self.h, &ov, &mut n, 1);
                            return Err(io::Error::new(
                                io::ErrorKind::TimedOut,
                                "tempo esgotado no pipe",
                            ));
                        }
                    }
                    ERROR_BROKEN_PIPE => return Ok(0),
                    e => return Err(io::Error::from_raw_os_error(e as i32)),
                }
            }
            let mut n = 0;
            if GetOverlappedResult(self.h, &ov, &mut n, 0) == 0 {
                return match GetLastError() {
                    ERROR_BROKEN_PIPE => Ok(0),
                    e => Err(io::Error::from_raw_os_error(e as i32)),
                };
            }
            Ok(n as usize)
        }
    }
}

impl Read for Pipe {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.transfer(buf.as_mut_ptr(), buf.len(), false)
    }
}

impl Write for Pipe {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        // A escrita não altera `buf`; o ponteiro mutável é exigência da assinatura comum.
        self.transfer(buf.as_ptr() as *mut u8, buf.len(), true)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

impl Drop for Pipe {
    fn drop(&mut self) {
        // SAFETY: handles abertos acima, fechados uma única vez.
        unsafe {
            CloseHandle(self.h);
            CloseHandle(self.ev);
        }
    }
}
