//! Programas instalados (Fase 3, etapa 2): entradas de desinstalação do
//! Registro e pacotes MSIX. Só leitura, pela interface `Sources`.
//!
//! A pasta de um programa vem de `InstallLocation` (confiança alta) ou é
//! deduzida do ícone ou do desinstalador (confiança média). Pastas amplas
//! demais (raiz da unidade, Windows, raiz de Arquivos de Programas, perfil,
//! cache de instaladores) nunca viram pasta de programa.

use std::path::{Path, PathBuf};

use crate::{local_dir, Hive, Sources, View};

/// Chave das entradas de desinstalação (nas três visões).
pub const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall";
const UNINSTALL: &str = UNINSTALL_KEY;
/// Repositório de pacotes MSIX do usuário.
pub const PACKAGES_KEY: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
const PACKAGES: &str = PACKAGES_KEY;

/// Uma entrada de desinstalação.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub name: String,
    pub publisher: Option<String>,
    pub version: Option<String>,
    /// Pasta de instalação, se conhecida e aceitável.
    pub location: Option<PathBuf>,
    /// A pasta foi deduzida (ícone ou desinstalador), não declarada.
    pub inferred: bool,
    /// Instalado pelo Windows Installer (MSI).
    pub msi: bool,
    /// Marcado como componente do sistema (não aparece em "Aplicativos").
    pub component: bool,
    /// Tamanho estimado declarado pelo instalador, em bytes.
    pub estimated: Option<u64>,
    /// Onde a entrada está, para o motivo ("HKLM\...\Uninstall\X").
    pub key: String,
    /// De qual valor veio a pasta.
    pub location_from: &'static str,
    /// Comando de desinstalação, como está no Registro.
    pub uninstaller: String,
}

/// Contagens da leitura (para medir a cobertura).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub entries: usize,
    pub updates_skipped: usize,
    pub declared: usize,
    pub inferred: usize,
    pub rejected_broad: usize,
    pub without_folder: usize,
}

/// Pacote MSIX registrado para o usuário.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub full_name: String,
    pub name: String,
    pub root: PathBuf,
    pub key: String,
}

fn eq(a: &str, b: &str) -> bool {
    a.eq_ignore_ascii_case(b)
}

/// Pasta ampla demais para ser "a pasta de um programa".
pub fn broad(path: &Path) -> bool {
    let s = path.to_string_lossy().replace('/', "\\");
    let parts: Vec<&str> = s.split('\\').filter(|p| !p.is_empty()).skip(1).collect();
    let p = |i: usize| parts.get(i).copied().unwrap_or("");
    let pf = |x: &str| eq(x, "Program Files") || eq(x, "Program Files (x86)");
    match parts.len() {
        0 => true,
        _ if eq(p(0), "Windows") || eq(p(0), "Windows.old") => true,
        _ if eq(p(0), "ProgramData") && (parts.len() == 1 || eq(p(1), "Package Cache")) => true,
        _ if pf(p(0))
            && (parts.len() == 1
                || eq(p(1), "Common Files")
                || eq(p(1), "InstallShield Installation Information")
                || eq(p(1), "WindowsApps")) =>
        {
            true
        }
        _ if eq(p(0), "Users") => {
            parts.len() <= 2
                || (eq(p(2), "AppData")
                    && (parts.len() <= 4
                        || (eq(p(3), "Local")
                            && (eq(p(4), "Temp") || eq(p(4), "Programs") && parts.len() == 5))))
                || (parts.len() == 3
                    && [
                        "Documents",
                        "Desktop",
                        "Downloads",
                        "Pictures",
                        "Videos",
                        "Music",
                    ]
                    .iter()
                    .any(|d| eq(p(2), d)))
        }
        _ => false,
    }
}

/// Caminho de um executável num texto como `"C:\X\a.exe",0` ou
/// `C:\X\unins000.exe /S`.
fn exe_path(s: &str) -> Option<PathBuf> {
    let s = s.trim();
    let raw = if let Some(rest) = s.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        let lower = s.to_ascii_lowercase();
        let end = lower.find(".exe")? + 4;
        &s[..end]
    };
    let raw = raw.split(',').next()?.trim();
    if !raw.to_ascii_lowercase().ends_with(".exe") {
        return None;
    }
    // Separado à mão: o caminho é do Windows mesmo nos testes em outro sistema.
    let name = raw.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    // Executáveis do Windows usados para desinstalar não dizem nada da pasta.
    if [
        "msiexec.exe",
        "rundll32.exe",
        "cmd.exe",
        "powershell.exe",
        "wscript.exe",
    ]
    .contains(&name.as_str())
    {
        return None;
    }
    local_dir(raw)
}

/// Pasta deduzida de um executável: a dele, subindo de uma subpasta de
/// desinstalação (`...\App\Uninstall\x.exe`).
fn dir_of(exe: &Path) -> Option<PathBuf> {
    let s = exe.to_string_lossy().replace('/', "\\");
    let mut d = &s[..s.rfind('\\')?];
    let last = d.rsplit('\\').next()?.to_ascii_lowercase();
    if ["uninstall", "uninst", "_uninst", "uninstaller"].contains(&last.as_str()) {
        d = &d[..d.rfind('\\')?];
    }
    local_dir(d)
}

/// Programas das entradas de desinstalação (HKLM 64 e 32 bits, HKCU).
pub fn installed(src: &dyn Sources) -> (Vec<Program>, Stats) {
    let mut out = Vec::new();
    let mut st = Stats::default();
    let places = [
        (Hive::LocalMachine, View::Native, "HKLM"),
        (Hive::LocalMachine, View::Bits32, r"HKLM\WOW6432Node"),
        (Hive::CurrentUser, View::Native, "HKCU"),
    ];
    for (hive, view, label) in places {
        for sub in src.reg_subkeys(hive, view, UNINSTALL).unwrap_or_default() {
            let key = format!(r"{UNINSTALL}\{sub}");
            let text = |v: &str| {
                src.reg_string(hive, view, &key, v)
                    .ok()
                    .flatten()
                    .map(|s| s.trim().to_owned())
                    .filter(|s| !s.is_empty())
            };
            let num = |v: &str| src.reg_u32(hive, view, &key, v).ok().flatten();
            let Some(name) = text("DisplayName") else {
                continue;
            };
            st.entries += 1;
            let release = text("ReleaseType").unwrap_or_default().to_ascii_lowercase();
            if text("ParentKeyName").is_some()
                || ["update", "hotfix", "security update", "service pack"]
                    .contains(&release.as_str())
            {
                st.updates_skipped += 1;
                continue;
            }
            let declared = text("InstallLocation").and_then(|s| local_dir(&s));
            let (mut location, mut inferred, mut from) = (None, false, "");
            if let Some(d) = declared {
                location = Some(d);
                from = "InstallLocation";
            } else if let Some(d) = text("DisplayIcon")
                .as_deref()
                .and_then(exe_path)
                .and_then(|e| dir_of(&e))
            {
                (location, inferred, from) = (Some(d), true, "DisplayIcon");
            } else if let Some(d) = text("UninstallString")
                .as_deref()
                .and_then(exe_path)
                .and_then(|e| dir_of(&e))
            {
                (location, inferred, from) = (Some(d), true, "UninstallString");
            }
            if location.as_deref().is_some_and(broad) {
                st.rejected_broad += 1;
                location = None;
            }
            match (&location, inferred) {
                (None, _) => st.without_folder += 1,
                (Some(_), false) => st.declared += 1,
                (Some(_), true) => st.inferred += 1,
            }
            out.push(Program {
                name,
                publisher: text("Publisher"),
                version: text("DisplayVersion"),
                location,
                inferred,
                msi: num("WindowsInstaller") == Some(1),
                component: num("SystemComponent") == Some(1),
                estimated: num("EstimatedSize").map(|kb| u64::from(kb) * 1024),
                key: format!(r"{label}\{key}"),
                location_from: from,
                uninstaller: text("UninstallString").unwrap_or_default(),
            });
        }
    }
    (out, st)
}

/// Nome legível de um pacote: `Microsoft.WindowsCalculator_11.2...` vira
/// "Windows Calculator".
pub fn package_title(full_name: &str) -> String {
    let id = full_name.split('_').next().unwrap_or(full_name);
    let last = id.rsplit('.').next().unwrap_or(id);
    let mut out = String::new();
    let mut prev_lower = false;
    for ch in last.chars() {
        if ch.is_uppercase() && prev_lower {
            out.push(' ');
        }
        prev_lower = ch.is_lowercase() || ch.is_ascii_digit();
        out.push(ch);
    }
    if out.is_empty() {
        full_name.to_owned()
    } else {
        out
    }
}

/// Pacotes MSIX do usuário atual (repositório de pacotes no Registro).
pub fn packages(src: &dyn Sources) -> Vec<Package> {
    let mut out = Vec::new();
    for full in src
        .reg_subkeys(Hive::CurrentUser, View::Native, PACKAGES)
        .unwrap_or_default()
    {
        let key = format!(r"{PACKAGES}\{full}");
        let Some(root) = src
            .reg_string(Hive::CurrentUser, View::Native, &key, "PackageRootFolder")
            .ok()
            .flatten()
            .and_then(|s| local_dir(&s))
        else {
            continue;
        };
        let name = src
            .reg_string(Hive::CurrentUser, View::Native, &key, "DisplayName")
            .ok()
            .flatten()
            .filter(|n| !n.trim().is_empty() && !n.starts_with('@'))
            .unwrap_or_else(|| package_title(&full));
        out.push(Package {
            full_name: full,
            name,
            root,
            key: format!(r"HKCU\{key}"),
        });
    }
    out
}

/// Componente usado por outros programas (redistribuíveis e runtimes).
pub fn shared_component(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        "redistributable",
        "visual c++",
        "runtime",
        ".net",
        "directx",
        "webview2",
        "vcredist",
        "windows sdk",
        "windows software development kit",
        "microsoft update health",
        "java(tm)",
        "openal",
        "physx",
    ]
    .iter()
    .any(|p| n.contains(p))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Memory, Value};

    fn t(s: &str) -> Value {
        Value::Text(s.into())
    }

    #[test]
    fn broad_folders_are_refused() {
        for p in [
            r"C:\",
            r"C:\Windows\System32",
            r"C:\Program Files",
            r"C:\Program Files (x86)\Common Files\X",
            r"C:\ProgramData",
            r"C:\ProgramData\Package Cache\{123}",
            r"C:\Users\Ana",
            r"C:\Users\Ana\AppData\Local",
            r"C:\Users\Ana\AppData\Local\Temp\inst",
            r"C:\Users\Ana\AppData\Local\Programs",
            r"C:\Users\Ana\Downloads",
            r"C:\Program Files\WindowsApps\Pacote",
        ] {
            assert!(broad(Path::new(p)), "{p}");
        }
        for p in [
            r"C:\Program Files\Mozilla Firefox",
            r"D:\Jogos",
            r"C:\Users\Ana\AppData\Local\Programs\Code",
            r"C:\Users\Ana\AppData\Local\Discord",
            r"C:\ProgramData\Fabricante\App",
            r"C:\Riot Games",
        ] {
            assert!(!broad(Path::new(p)), "{p}");
        }
    }

    #[test]
    fn executable_paths_from_registry_texts() {
        assert_eq!(
            exe_path(r#""C:\Program Files\App\app.exe",0"#),
            Some(PathBuf::from(r"C:\Program Files\App\app.exe"))
        );
        assert_eq!(
            exe_path(r"C:\Program Files\App\unins000.exe /SILENT"),
            Some(PathBuf::from(r"C:\Program Files\App\unins000.exe"))
        );
        assert_eq!(exe_path(r"MsiExec.exe /X{ABC}"), None);
        assert_eq!(exe_path(r"C:\Windows\System32\rundll32.exe x.dll"), None);
        assert_eq!(exe_path(r"C:\App\icone.ico"), None);
        assert_eq!(exe_path(r"\\servidor\x.exe"), None);
        assert_eq!(
            dir_of(Path::new(r"C:\App\Uninstall\u.exe")),
            Some(PathBuf::from(r"C:\App"))
        );
    }

    #[test]
    fn uninstall_entries_become_programs() {
        let k = |s: &str| format!(r"{UNINSTALL}\{s}");
        let m = Memory::new()
            .key(
                Hive::LocalMachine,
                View::Native,
                &k("Firefox"),
                &[
                    ("DisplayName", t("Mozilla Firefox")),
                    ("Publisher", t("Mozilla")),
                    ("InstallLocation", t(r"C:\Program Files\Mozilla Firefox\")),
                    ("EstimatedSize", Value::Number(250_000)),
                ],
            )
            .key(
                Hive::LocalMachine,
                View::Bits32,
                &k("{GUID-7z}"),
                &[
                    ("DisplayName", t("7-Zip")),
                    (
                        "DisplayIcon",
                        t(r#""C:\Program Files (x86)\7-Zip\7zFM.exe",0"#),
                    ),
                    ("WindowsInstaller", Value::Number(1)),
                ],
            )
            .key(
                Hive::CurrentUser,
                View::Native,
                &k("Jogo"),
                &[
                    ("DisplayName", t("Jogo")),
                    (
                        "UninstallString",
                        t(r"D:\Jogos\Jogo\Uninstall\unins000.exe /S"),
                    ),
                ],
            )
            .key(
                Hive::LocalMachine,
                View::Native,
                &k("Raiz"),
                &[
                    ("DisplayName", t("Instalador descuidado")),
                    ("InstallLocation", t(r"C:\")),
                ],
            )
            .key(
                Hive::LocalMachine,
                View::Native,
                &k("KB1"),
                &[
                    ("DisplayName", t("Atualização")),
                    ("ParentKeyName", t("Office")),
                ],
            )
            .key(
                Hive::LocalMachine,
                View::Native,
                &k("VC"),
                &[
                    (
                        "DisplayName",
                        t("Microsoft Visual C++ 2022 X64 Minimum Runtime"),
                    ),
                    ("SystemComponent", Value::Number(1)),
                    ("UninstallString", t("MsiExec.exe /X{1}")),
                ],
            )
            .key(
                Hive::LocalMachine,
                View::Native,
                &k("SemNome"),
                &[("Publisher", t("x"))],
            );
        let (p, st) = installed(&m);
        assert_eq!(
            st,
            Stats {
                entries: 6,
                updates_skipped: 1,
                declared: 1,
                inferred: 2,
                rejected_broad: 1,
                without_folder: 2,
            }
        );
        let by = |n: &str| p.iter().find(|x| x.name == n).unwrap();
        let ff = by("Mozilla Firefox");
        assert_eq!(
            ff.location,
            Some(PathBuf::from(r"C:\Program Files\Mozilla Firefox"))
        );
        assert!(!ff.inferred);
        assert_eq!(ff.estimated, Some(250_000 * 1024));
        assert!(ff.key.starts_with(r"HKLM\SOFTWARE"));
        let z = by("7-Zip");
        assert_eq!(
            (z.location.clone(), z.inferred, z.msi),
            (
                Some(PathBuf::from(r"C:\Program Files (x86)\7-Zip")),
                true,
                true
            )
        );
        assert!(z.key.starts_with(r"HKLM\WOW6432Node"));
        assert_eq!(by("Jogo").location, Some(PathBuf::from(r"D:\Jogos\Jogo")));
        assert_eq!(by("Instalador descuidado").location, None);
        let vc = by("Microsoft Visual C++ 2022 X64 Minimum Runtime");
        assert!(vc.component && shared_component(&vc.name));
    }

    #[test]
    fn packages_from_the_repository() {
        let k = |s: &str| format!(r"{PACKAGES}\{s}");
        let m = Memory::new()
            .key(Hive::CurrentUser, View::Native, &k("Microsoft.WindowsCalculator_11.2_x64__8wekyb3d8bbwe"), &[
                ("DisplayName", t("@{Microsoft.WindowsCalculator?ms-resource://x}")),
                ("PackageRootFolder", t(r"C:\Program Files\WindowsApps\Microsoft.WindowsCalculator_11.2_x64__8wekyb3d8bbwe")),
            ])
            .key(Hive::CurrentUser, View::Native, &k("Editora.Jogo_1.0_x64__abc"), &[
                ("DisplayName", t("Jogo Legal")),
                ("PackageRootFolder", t(r"D:\XboxGames\Jogo Legal\Content")),
            ])
            .key(Hive::CurrentUser, View::Native, &k("SemPasta_1_x64__a"), &[("DisplayName", t("x"))]);
        let p = packages(&m);
        assert_eq!(p.len(), 2);
        let calc = p
            .iter()
            .find(|x| x.full_name.starts_with("Microsoft.Windows"))
            .unwrap();
        assert_eq!(calc.name, "Windows Calculator");
        assert!(p
            .iter()
            .any(|x| x.name == "Jogo Legal"
                && x.root == Path::new(r"D:\XboxGames\Jogo Legal\Content")));
        assert_eq!(package_title("Contoso.MyApp2_1_x64__z"), "My App2");
    }
}
