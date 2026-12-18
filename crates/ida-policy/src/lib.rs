//! Política "somente leitura por construção".
//!
//! Até a Fase 5, nenhum código de produção (`crates/*/src`) pode chamar APIs
//! que criam, alteram, movem ou apagam arquivos, nem escrever no Registro.
//! A verificação roda em `cargo test` e no CI. Código de teste (`tests/`)
//! pode criar arquivos temporários e não é verificado.
//!
//! Quando a Fase 5 começar, o executor ficará num crate próprio (`ida-exec`),
//! a única exceção listada em `ALLOWED_WRITERS`.

/// Crates que podem gravar, e só no arquivo `src/guarded.rs` (ADR 0010).
pub const ALLOWED_WRITERS: &[&str] = &["ida-store", "ida-exec"];

/// Fase 5 (ADR 0015): só estes crates podem depender do executor.
pub const EXECUTOR_USERS: &[&str] = &["ida-app"];

/// Crates que só escrevem num pipe (ADR 0011): no `src/guarded.rs` deles só
/// estes termos são aceitos, e o arquivo precisa conter a trava do prefixo de pipe.
pub const PIPE_WRITERS: &[&str] = &["ida-broker"];
pub const PIPE_TERMS: &[&str] = &["WriteFile", "GENERIC_WRITE"];
pub const PIPE_GUARD: &str = r"\\.\pipe\";

/// ADR 0014 e 0016: os arquivos que leem conteúdo para resumir (hash):
/// (crate, arquivo em `src/`). Ele precisa abrir com `NO_RECALL`, para nunca
/// baixar um arquivo da nuvem, e nenhum outro arquivo calcula hash de conteúdo.
pub const CONTENT_READERS: &[(&str, &str)] = &[
    ("ida-core", "conteudo.rs"),
    // ADR 0016: a cópia verificada confere cada arquivo copiado.
    ("ida-exec", "guarded.rs"),
];
pub const NO_RECALL: &str = "FILE_FLAG_OPEN_NO_RECALL";

/// ADR 0015 e 0017: só estes arquivos de produção iniciam processos (o
/// auxiliar, o DISM do executor e o DISM do auxiliar elevado). Qualquer outro lugar que inicie um programa falha o teste.
pub const PROCESS_STARTERS: &[(&str, &str)] = &[
    ("ida-broker", "session.rs"),
    ("ida-broker", "server.rs"),
    ("ida-exec", "guarded.rs"),
];
pub const PROCESS_TERMS: &[&str] = &["Command::new", "CreateProcess", "ShellExecute", "WinExec"];
pub const CONTENT_HASH_TERMS: &[&str] = &["BCryptHashData", "BCryptHash("];

/// Único arquivo de um crate de `ALLOWED_WRITERS` onde APIs de escrita são aceitas.
pub const GUARDED_FILE: &str = "guarded.rs";

/// Chamadas proibidas fora de `ALLOWED_WRITERS`.
pub const FORBIDDEN: &[&str] = &[
    // std
    "remove_file",
    "remove_dir",
    "fs::rename",
    "fs::write",
    "fs::copy",
    "File::create",
    "OpenOptions",
    "set_permissions",
    "fs::hard_link",
    "os::unix::fs::symlink",
    "symlink_file",
    "symlink_dir",
    "fs::create_dir",
    // Win32: escrita, exclusão, movimentação
    "DeleteFileW",
    "DeleteFileA",
    "RemoveDirectoryW",
    "MoveFileW",
    "MoveFileExW",
    "MoveFileWithProgressW",
    "CopyFileW",
    "CopyFileExW",
    "CopyFile2",
    "ReplaceFileW",
    "WriteFile",
    "SetFileInformationByHandle",
    "SetFileAttributesW",
    "SetEndOfFile",
    "CreateHardLinkW",
    "CreateSymbolicLinkW",
    "CreateDirectoryW",
    "SHFileOperation",
    "SHEmptyRecycleBin",
    "IFileOperation",
    "FILE_FLAG_DELETE_ON_CLOSE",
    "GENERIC_WRITE",
    "FILE_GENERIC_WRITE",
    "FILE_WRITE_DATA",
    "FILE_APPEND_DATA",
    "FILE_WRITE_ATTRIBUTES",
    "CREATE_ALWAYS",
    "CREATE_NEW",
    "OPEN_ALWAYS",
    "TRUNCATE_EXISTING",
    "FSCTL_SET_",
    "FSCTL_DELETE_",
    // Registro
    "RegSetValue",
    "RegSetKeyValue",
    "RegCreateKey",
    "RegDeleteKey",
    "RegDeleteValue",
    "RegDeleteTree",
    "RegSaveKey",
    "RegRestoreKey",
    "RegReplaceKey",
    "RegLoadKey",
    "RegUnLoadKey",
    "RegRenameKey",
    "RegCopyTree",
    "RegSetKeySecurity",
    "RegFlushKey",
    // Direitos de escrita pedidos ao abrir uma chave (ADR 0013: provedores só leem)
    "KEY_WRITE",
    "KEY_SET_VALUE",
    "KEY_CREATE_SUB_KEY",
    "KEY_CREATE_LINK",
    "KEY_ALL_ACCESS",
];

/// Remove comentários de linha (`//`) para não acusar documentação.
fn strip_comment(line: &str) -> &str {
    match line.find("//") {
        Some(i) => &line[..i],
        None => line,
    }
}

/// Devolve (linha, termo) de cada uso proibido em um arquivo-fonte.
pub fn violations(source: &str) -> Vec<(usize, &'static str)> {
    let mut v = Vec::new();
    for (n, line) in source.lines().enumerate() {
        let code = strip_comment(line);
        for &term in FORBIDDEN {
            if code.contains(term) {
                v.push((n + 1, term));
            }
        }
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_forbidden_calls_but_not_comments() {
        let src = "let f = std::fs::File::create(p)?; // ok\n// DeleteFileW(x) só em comentário\nunsafe { MoveFileExW(a, b, 0) };";
        let v = violations(src);
        assert_eq!(v, vec![(1, "File::create"), (3, "MoveFileExW")]);
    }

    #[test]
    fn registry_writes_are_refused_but_reads_pass() {
        assert!(
            violations("RegOpenKeyExW(h, p, 0, KEY_READ | KEY_WOW64_64KEY, &mut k)").is_empty()
        );
        assert_eq!(
            violations("RegOpenKeyExW(h, p, 0, KEY_SET_VALUE, &mut k)"),
            vec![(1, "KEY_SET_VALUE")]
        );
        assert_eq!(
            violations("RegSaveKeyExW(k, f, null(), 0)"),
            vec![(1, "RegSaveKey")]
        );
    }

    #[test]
    fn read_only_share_modes_are_allowed() {
        assert!(violations(
            "FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, OPEN_EXISTING, GENERIC_READ"
        )
        .is_empty());
    }
}
