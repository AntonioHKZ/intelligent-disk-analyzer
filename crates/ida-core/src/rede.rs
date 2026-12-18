//! Um `GET` por HTTPS, com o WinHTTP do próprio Windows (sem dependência nova):
//! usa o proxy do sistema, confere o certificado, segue redirecionamentos só
//! de HTTPS para HTTPS e não guarda nem envia cookies (ADR 0005: nada de
//! identificador). Só a atualização das regras usa.

/// Baixa `url` (precisa ser `https://`), recusando respostas maiores que `limit`.
pub fn get(url: &str, limit: usize) -> Result<Vec<u8>, String> {
    let rest = url
        .strip_prefix("https://")
        .ok_or("só endereços https:// são aceitos")?;
    let (host, path) = rest.split_once('/').ok_or("endereço sem caminho")?;
    if host.is_empty() || host.contains([':', '@']) {
        return Err("endereço inválido".into());
    }
    imp::get(host, &format!("/{path}"), limit)
}

#[cfg(windows)]
mod imp {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Networking::WinHttp::*;

    struct Handle(*mut c_void);
    impl Drop for Handle {
        fn drop(&mut self) {
            // SAFETY: alça aberta pelo WinHTTP e fechada uma única vez.
            unsafe { WinHttpCloseHandle(self.0) };
        }
    }
    fn open(h: *mut c_void, what: &str) -> Result<Handle, String> {
        if h.is_null() {
            Err(format!(
                "{what} falhou ({})",
                std::io::Error::last_os_error()
            ))
        } else {
            Ok(Handle(h))
        }
    }
    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }
    fn set_u32(h: &Handle, option: u32, value: u32) {
        // SAFETY: opção numérica de 4 bytes em alça válida. Se o Windows não
        // conhecer a opção, segue com o padrão (que já é o seguro).
        unsafe {
            WinHttpSetOption(h.0, option, (&value as *const u32).cast(), 4);
        }
    }

    pub fn get(host: &str, path: &str, limit: usize) -> Result<Vec<u8>, String> {
        let agent = wide(concat!(
            "IntelligentDiskAnalyzer/",
            env!("CARGO_PKG_VERSION")
        ));
        let (host, path, verb) = (wide(host), wide(path), wide("GET"));
        // SAFETY: todas as cadeias terminam em zero e vivem até o fim da função;
        // as alças são fechadas por `Handle` na ordem inversa.
        unsafe {
            let session = open(
                WinHttpOpen(
                    agent.as_ptr(),
                    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
                    null(),
                    null(),
                    0,
                ),
                "WinHttpOpen",
            )?;
            set_u32(
                &session,
                WINHTTP_OPTION_SECURE_PROTOCOLS,
                WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_2 | WINHTTP_FLAG_SECURE_PROTOCOL_TLS1_3,
            );
            WinHttpSetTimeouts(session.0, 10_000, 10_000, 15_000, 30_000);
            let conn = open(
                WinHttpConnect(session.0, host.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0),
                "conexão",
            )?;
            let req = open(
                WinHttpOpenRequest(
                    conn.0,
                    verb.as_ptr(),
                    path.as_ptr(),
                    null(),
                    null(),
                    null(),
                    WINHTTP_FLAG_SECURE,
                ),
                "pedido",
            )?;
            set_u32(
                &req,
                WINHTTP_OPTION_DISABLE_FEATURE,
                WINHTTP_DISABLE_COOKIES,
            );
            set_u32(
                &req,
                WINHTTP_OPTION_REDIRECT_POLICY,
                WINHTTP_OPTION_REDIRECT_POLICY_DISALLOW_HTTPS_TO_HTTP,
            );
            if WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0) == 0
                || WinHttpReceiveResponse(req.0, null_mut()) == 0
            {
                return Err(format!(
                    "sem resposta ({})",
                    std::io::Error::last_os_error()
                ));
            }
            let mut status = 0u32;
            let mut len = 4u32;
            if WinHttpQueryHeaders(
                req.0,
                WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
                null(),
                (&mut status as *mut u32).cast(),
                &mut len,
                null_mut(),
            ) == 0
            {
                return Err("resposta sem código".into());
            }
            match status {
                200 => {}
                404 => return Err("nada publicado nesse endereço ainda (404)".into()),
                _ => return Err(format!("o servidor respondeu {status}")),
            }
            let mut body = Vec::new();
            let mut buf = vec![0u8; 64 * 1024];
            loop {
                let mut got = 0u32;
                if WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut got) == 0
                {
                    return Err(format!(
                        "leitura interrompida ({})",
                        std::io::Error::last_os_error()
                    ));
                }
                if got == 0 {
                    return Ok(body);
                }
                if body.len() + got as usize > limit {
                    return Err("resposta maior que o esperado".into());
                }
                body.extend_from_slice(&buf[..got as usize]);
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn get(_host: &str, _path: &str, _limit: usize) -> Result<Vec<u8>, String> {
        Err("atualização pela internet só no Windows".into())
    }
}

#[cfg(test)]
mod tests {
    use super::get;

    #[test]
    fn only_https_urls() {
        for bad in [
            "http://github.com/x",
            "ftp://x/y",
            "https://",
            "https://host",
            "https://user@host/x",
            "https://host:80/x",
        ] {
            assert!(get(bad, 10).is_err(), "{bad}");
        }
    }
}
