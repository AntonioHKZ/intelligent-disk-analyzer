//! O único lugar que lê **conteúdo** de arquivos (ADR 0014): para os
//! duplicados. Abre só para leitura, com `FILE_FLAG_OPEN_NO_RECALL` (um
//! arquivo da nuvem nunca é baixado) e recusa o que o Windows marca como
//! offline ou a buscar na nuvem. Resume com SHA-256 do Windows (CNG), sem
//! dependência nova. O `ida-policy` confere que este arquivo usa a flag e que
//! nenhum outro calcula hash de conteúdo.

use std::sync::atomic::AtomicBool;

use crate::dups::Hasher;

/// SHA-256 pelo Windows; lê em blocos de 1 MB.
#[derive(Default)]
pub struct Sha256Files {
    buf: Vec<u8>,
}

#[cfg(windows)]
mod imp {
    use std::ptr::{null, null_mut};
    use std::sync::atomic::{AtomicBool, Ordering};

    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Security::Cryptography::{
        BCryptCreateHash, BCryptDestroyHash, BCryptFinishHash, BCryptHashData, BCRYPT_HASH_HANDLE,
        BCRYPT_SHA256_ALG_HANDLE,
    };
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, GetFileInformationByHandle, ReadFile, BY_HANDLE_FILE_INFORMATION,
        FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
        FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_FLAG_OPEN_NO_RECALL, FILE_FLAG_SEQUENTIAL_SCAN,
        FILE_READ_DATA, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
        SYNCHRONIZE,
    };
    use windows_sys::Win32::System::IO::OVERLAPPED;

    struct File(HANDLE);
    impl Drop for File {
        fn drop(&mut self) {
            // SAFETY: alça aberta por `open` e fechada uma única vez.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Abre só para ler dados, sem nunca baixar da nuvem.
    fn open(path: &str) -> Result<File, String> {
        // Prefixo para caminhos longos.
        let full = if path.starts_with(r"\\") {
            path.to_owned()
        } else {
            format!(r"\\?\{path}")
        };
        let w: Vec<u16> = full.encode_utf16().chain([0]).collect();
        // SAFETY: caminho terminado em zero; nada de escrita é pedido.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                FILE_READ_DATA | SYNCHRONIZE,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_NO_RECALL | FILE_FLAG_SEQUENTIAL_SCAN,
                null_mut(),
            )
        };
        if h == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let f = File(h);
        // SAFETY: estrutura zerada é válida para a saída da função.
        let mut info: BY_HANDLE_FILE_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: alça válida e estrutura do tamanho certo.
        if unsafe { GetFileInformationByHandle(f.0, &mut info) } == 0 {
            return Err(std::io::Error::last_os_error().to_string());
        }
        let nuvem = FILE_ATTRIBUTE_OFFLINE
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
            | FILE_ATTRIBUTE_RECALL_ON_OPEN;
        if info.dwFileAttributes & nuvem != 0 {
            return Err("arquivo na nuvem: não é lido".into());
        }
        Ok(f)
    }

    /// Lê até `buf.len()` bytes a partir de `offset`.
    fn read_at(f: &File, offset: u64, buf: &mut [u8]) -> Result<usize, String> {
        // SAFETY: OVERLAPPED zerado com o deslocamento; alça síncrona, então a
        // leitura termina antes de `ReadFile` voltar.
        let mut ov: OVERLAPPED = unsafe { std::mem::zeroed() };
        ov.Anonymous.Anonymous.Offset = offset as u32;
        ov.Anonymous.Anonymous.OffsetHigh = (offset >> 32) as u32;
        let mut got = 0u32;
        let ok = unsafe {
            ReadFile(
                f.0,
                buf.as_mut_ptr(),
                buf.len().min(u32::MAX as usize) as u32,
                &mut got,
                &mut ov,
            )
        };
        if ok == 0 {
            let e = std::io::Error::last_os_error();
            // Fim do arquivo numa leitura posicional.
            if e.raw_os_error() == Some(38) {
                return Ok(0);
            }
            return Err(e.to_string());
        }
        Ok(got as usize)
    }

    struct Sha(BCRYPT_HASH_HANDLE);
    impl Sha {
        fn new() -> Result<Sha, String> {
            let mut h: BCRYPT_HASH_HANDLE = null_mut();
            // SAFETY: pseudo-alça do SHA-256 (Windows 10+); objeto de hash
            // alocado pelo próprio CNG.
            let st = unsafe {
                BCryptCreateHash(
                    BCRYPT_SHA256_ALG_HANDLE,
                    &mut h,
                    null_mut(),
                    0,
                    null(),
                    0,
                    0,
                )
            };
            if st != 0 {
                return Err(format!("BCryptCreateHash: {st:#x}"));
            }
            Ok(Sha(h))
        }
        fn update(&mut self, data: &[u8]) -> Result<(), String> {
            for chunk in data.chunks(u32::MAX as usize) {
                // SAFETY: alça de hash válida; o CNG só lê o buffer.
                let st = unsafe { BCryptHashData(self.0, chunk.as_ptr(), chunk.len() as u32, 0) };
                if st != 0 {
                    return Err(format!("BCryptHashData: {st:#x}"));
                }
            }
            Ok(())
        }
        fn finish(self) -> Result<[u8; 32], String> {
            let mut out = [0u8; 32];
            // SAFETY: saída de 32 bytes, o tamanho do SHA-256.
            let st = unsafe { BCryptFinishHash(self.0, out.as_mut_ptr(), 32, 0) };
            if st != 0 {
                return Err(format!("BCryptFinishHash: {st:#x}"));
            }
            Ok(out)
        }
    }
    impl Drop for Sha {
        fn drop(&mut self) {
            // SAFETY: alça criada por `BCryptCreateHash`.
            unsafe { BCryptDestroyHash(self.0) };
        }
    }

    pub fn partial(
        buf: &mut Vec<u8>,
        path: &str,
        size: u64,
        edge: u64,
    ) -> Result<[u8; 32], String> {
        let f = open(path)?;
        let mut sha = Sha::new()?;
        sha.update(&size.to_le_bytes())?;
        buf.resize(edge as usize, 0);
        let n = read_at(&f, 0, buf)?;
        sha.update(&buf[..n])?;
        let tail = size.saturating_sub(edge);
        let n = read_at(&f, tail, buf)?;
        sha.update(&buf[..n])?;
        sha.finish()
    }

    pub fn full(buf: &mut Vec<u8>, path: &str, cancel: &AtomicBool) -> Result<[u8; 32], String> {
        let f = open(path)?;
        let mut sha = Sha::new()?;
        buf.resize(1024 * 1024, 0);
        let mut off = 0u64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelado".into());
            }
            let n = read_at(&f, off, buf)?;
            if n == 0 {
                break;
            }
            sha.update(&buf[..n])?;
            off += n as u64;
        }
        sha.finish()
    }
}

#[cfg(windows)]
impl Hasher for Sha256Files {
    fn partial(&mut self, path: &str, size: u64) -> Result<[u8; 32], String> {
        imp::partial(&mut self.buf, path, size, crate::dups::EDGE)
    }
    fn full(&mut self, path: &str, _size: u64, cancel: &AtomicBool) -> Result<[u8; 32], String> {
        imp::full(&mut self.buf, path, cancel)
    }
}

#[cfg(not(windows))]
impl Hasher for Sha256Files {
    fn partial(&mut self, _path: &str, _size: u64) -> Result<[u8; 32], String> {
        let _ = &self.buf;
        Err("só no Windows".into())
    }
    fn full(&mut self, _path: &str, _size: u64, _cancel: &AtomicBool) -> Result<[u8; 32], String> {
        Err("só no Windows".into())
    }
}
