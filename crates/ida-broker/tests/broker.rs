//! Sessão real com o executável do auxiliar (ADR 0011).
//! Sem administrador, o auxiliar responde "exige administrador"; no CI
//! (runner Windows, administrador) a MFT chega pelo pipe.
#![cfg(windows)]

use std::path::Path;

use ida_broker::protocol::ErrorCode;
use ida_broker::session::{BrokerError, Session};

fn exe() -> &'static Path {
    Path::new(env!("CARGO_BIN_EXE_ida-broker"))
}

fn elevated() -> bool {
    // `net session` só funciona como administrador.
    std::process::Command::new("net")
        .arg("session")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn system_drive() -> char {
    std::env::var("SystemDrive")
        .ok()
        .and_then(|s| s.chars().next())
        .unwrap_or('C')
}

#[test]
fn read_mft_through_the_pipe() {
    let mut s = Session::start_same_privilege(exe()).expect("sessão com o auxiliar");
    match s.read_mft(system_drive()) {
        Ok(r) => {
            assert!(elevated(), "a MFT só deveria ser lida com administrador");
            assert_eq!(r.filesystem.as_deref(), Some("NTFS"));
            assert!(r.index.len() > 10_000, "{} entradas", r.index.len());
            assert_eq!(r.index.stats().orphans, 0);
            assert_eq!(r.counters.corrupt_records, 0);
        }
        Err(BrokerError::Remote {
            code: ErrorCode::NeedsElevation,
            ..
        }) => assert!(!elevated(), "com administrador a MFT deveria ser lida"),
        Err(e) => panic!("resposta inesperada: {e}"),
    }
    // A sessão continua utilizável depois de um pedido.
    assert!(matches!(s.read_mft('1'), Err(BrokerError::Protocol(_))));
    s.close();
}

#[test]
fn a_program_that_is_not_the_broker_is_refused() {
    // whoami recusa os argumentos e termina sem conectar: a sessão precisa
    // falhar logo, sem esperar o tempo-limite.
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let cmd = format!(r"{root}\System32\whoami.exe");
    let t = std::time::Instant::now();
    match Session::start_same_privilege(Path::new(&cmd)) {
        Err(BrokerError::Refused(_)) => {}
        Err(e) => panic!("erro inesperado: {e}"),
        Ok(_) => panic!("um programa qualquer não pode abrir a sessão"),
    }
    assert!(t.elapsed().as_secs() < 10, "demorou {:?}", t.elapsed());
}

#[test]
fn broker_rejects_bad_arguments() {
    for args in [
        vec![],
        vec![
            "--pipe",
            "C:\\Windows\\win.ini",
            "--segredo",
            "00",
            "--pid",
            "1",
        ],
        vec![
            "--pipe",
            "ida-broker-zz",
            "--segredo",
            &"0".repeat(32),
            "--pid",
            "1",
        ],
    ] {
        let st = std::process::Command::new(exe())
            .args(&args)
            .status()
            .unwrap();
        assert!(!st.success(), "{args:?}");
    }
}

/// Executáveis do Windows (dono TrustedInstaller, só administradores alteram) são confiáveis.
#[test]
fn system_executables_pass_the_trust_check() {
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let whoami = Path::new(&root).join("System32").join("whoami.exe");
    ida_broker::trust::check_executable(&whoami).expect("whoami.exe deveria ser confiável");
}

/// Um executável que o usuário pode alterar não pode ser elevado.
#[test]
fn user_writable_executables_are_refused() {
    use ida_broker::trust::{check_executable, TrustError};
    // O auxiliar de desenvolvimento fica em target\, gravável pelo usuário.
    let r = check_executable(exe());
    assert!(
        matches!(
            r,
            Err(TrustError::Writable { .. } | TrustError::Owner { .. })
        ),
        "{r:?}"
    );
    // Uma cópia num diretório temporário também.
    let tmp = std::env::temp_dir().join(format!("ida-trust-{}.exe", std::process::id()));
    std::fs::copy(exe(), &tmp).unwrap();
    let r = check_executable(&tmp);
    let _ = std::fs::remove_file(&tmp);
    assert!(r.is_err(), "cópia em %TEMP% aceita");
}

/// LerUsn pelo pipe: com administrador (CI), a criação de um arquivo aparece;
/// sem administrador, "exige administrador".
#[test]
fn read_usn_through_the_pipe() {
    let dir = std::env::temp_dir();
    let Some(pos) = ida_scan::usn::journal_position(&dir) else {
        eprintln!("volume sem diário: teste ignorado");
        return;
    };
    let name = format!("ida-usn-broker-{}-{}.bin", std::process::id(), pos.next_usn);
    let f = dir.join(&name);
    std::fs::write(&f, b"abc").unwrap();
    let letter = dir.to_string_lossy().chars().next().unwrap();
    let mut s = Session::start_same_privilege(exe()).expect("sessão");
    let r = s.read_usn(letter, pos.journal_id, pos.next_usn);
    let _ = std::fs::remove_file(&f);
    match r {
        Ok(u) => {
            assert!(elevated());
            assert_eq!(u.journal_id, pos.journal_id);
            let c = u
                .changes
                .iter()
                .find(|c| c.name == name)
                .expect("criação registrada");
            assert!(c.created);
        }
        Err(BrokerError::Remote {
            code: ErrorCode::NeedsElevation,
            ..
        }) => assert!(!elevated()),
        Err(e) => panic!("resposta inesperada: {e}"),
    }
    // Diário com outro identificador: o auxiliar responde "analise de novo"
    // (com administrador) ou "exige administrador" (sem).
    match s.read_usn(letter, pos.journal_id ^ 1, pos.next_usn) {
        Err(BrokerError::Remote { code, .. }) => {
            assert!(
                matches!(code, ErrorCode::Stale | ErrorCode::NeedsElevation),
                "{code:?}"
            )
        }
        Ok(_) => panic!("diário trocado não pode ser aceito"),
        Err(e) => panic!("resposta inesperada: {e}"),
    }
    s.close();
}
