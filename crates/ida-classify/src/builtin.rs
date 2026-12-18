//! Proteções embutidas no binário (ADR 0013, camada 1). Um pacote de regras
//! pode acrescentar proteções, nunca rebaixar estas (ADR 0005).

use ida_index::{Index, NodeId};

use crate::{Category, Claim, Confidence, Evidence, Layer, Safety, Scope};

/// O que se sabe da raiz analisada.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Context {
    /// A raiz é a de uma unidade (não uma pasta qualquer).
    pub volume_root: bool,
    /// A unidade é a do Windows.
    pub system_volume: bool,
    /// Nome da pasta do perfil do usuário atual dentro de `Users`.
    pub current_user: Option<String>,
}

struct Rule {
    path: &'static [&'static str],
    scope: Scope,
    category: Category,
    safety: Safety,
    what: &'static str,
}

const fn r(
    path: &'static [&'static str],
    scope: Scope,
    category: Category,
    safety: Safety,
    what: &'static str,
) -> Rule {
    Rule {
        path,
        scope,
        category,
        safety,
        what,
    }
}

use Category::{SharedComponent, System, UserData};
use Safety::{DoNotModify, Protected};
use Scope::{Node, Subtree};

/// Em qualquer unidade.
const ANY_VOLUME: &[Rule] = &[
    r(&["$Recycle.Bin"], Subtree, System, Protected, "Lixeira"),
    r(
        &["System Volume Information"],
        Subtree,
        System,
        Protected,
        "Pontos de restauração e dados do sistema",
    ),
    r(
        &["pagefile.sys"],
        Node,
        System,
        Protected,
        "Memória virtual do Windows",
    ),
    r(
        &["swapfile.sys"],
        Node,
        System,
        Protected,
        "Memória virtual dos aplicativos da Store",
    ),
    r(
        &["hiberfil.sys"],
        Node,
        System,
        Protected,
        "Arquivo de hibernação do Windows",
    ),
    r(
        &["DumpStack.log.tmp"],
        Node,
        System,
        Protected,
        "Registro de falhas do Windows em uso",
    ),
    r(
        &["DumpStack.log"],
        Node,
        System,
        Protected,
        "Registro de falhas do Windows",
    ),
    r(
        &["Recovery"],
        Subtree,
        System,
        Protected,
        "Ambiente de recuperação do Windows",
    ),
    r(
        &["$WinREAgent"],
        Subtree,
        System,
        Protected,
        "Atualização do ambiente de recuperação",
    ),
    r(
        &["Config.Msi"],
        Subtree,
        System,
        Protected,
        "Desfazer de instalações em andamento",
    ),
    r(
        &["$SysReset"],
        Subtree,
        System,
        DoNotModify,
        "Restauração do Windows",
    ),
    r(
        &["$Windows.~BT"],
        Subtree,
        System,
        DoNotModify,
        "Arquivos de atualização do Windows",
    ),
    r(
        &["$Windows.~WS"],
        Subtree,
        System,
        DoNotModify,
        "Arquivos de atualização do Windows",
    ),
    r(
        &["$GetCurrent"],
        Subtree,
        System,
        DoNotModify,
        "Arquivos de atualização do Windows",
    ),
];

/// Só na unidade do Windows.
const SYSTEM_VOLUME: &[Rule] = &[
    r(&["Windows"], Subtree, System, Protected, "Pasta do Windows"),
    r(
        &["Boot"],
        Subtree,
        System,
        Protected,
        "Inicialização do Windows",
    ),
    r(
        &["EFI"],
        Subtree,
        System,
        Protected,
        "Inicialização do Windows",
    ),
    r(
        &["bootmgr"],
        Node,
        System,
        Protected,
        "Inicialização do Windows",
    ),
    r(
        &["BOOTNXT"],
        Node,
        System,
        Protected,
        "Inicialização do Windows",
    ),
    r(
        &["BOOTSECT.BAK"],
        Node,
        System,
        Protected,
        "Inicialização do Windows",
    ),
    r(
        &["Windows.old"],
        Subtree,
        System,
        DoNotModify,
        "Instalação anterior do Windows",
    ),
    r(
        &["PerfLogs"],
        Subtree,
        System,
        DoNotModify,
        "Relatórios de desempenho do Windows",
    ),
    r(
        &["inetpub"],
        Subtree,
        System,
        DoNotModify,
        "Servidor web do Windows (IIS)",
    ),
    r(
        &["Program Files"],
        Node,
        System,
        Protected,
        "Pasta de programas do Windows",
    ),
    r(
        &["Program Files (x86)"],
        Node,
        System,
        Protected,
        "Pasta de programas de 32 bits do Windows",
    ),
    r(
        &["Program Files", "WindowsApps"],
        Subtree,
        System,
        Protected,
        "Aplicativos da Microsoft Store",
    ),
    r(
        &["Program Files", "ModifiableWindowsApps"],
        Subtree,
        System,
        Protected,
        "Aplicativos da Microsoft Store",
    ),
    r(
        &["Program Files", "Common Files"],
        Subtree,
        SharedComponent,
        DoNotModify,
        "Arquivos compartilhados entre programas",
    ),
    r(
        &["Program Files (x86)", "Common Files"],
        Subtree,
        SharedComponent,
        DoNotModify,
        "Arquivos compartilhados entre programas",
    ),
    r(
        &["Program Files", "InstallShield Installation Information"],
        Subtree,
        SharedComponent,
        DoNotModify,
        "Dados dos instaladores (usados para reparar e desinstalar)",
    ),
    r(
        &[
            "Program Files (x86)",
            "InstallShield Installation Information",
        ],
        Subtree,
        SharedComponent,
        DoNotModify,
        "Dados dos instaladores (usados para reparar e desinstalar)",
    ),
    // Nome traduzido que alguns instaladores criam em Windows em português.
    r(
        &["Program Files", "Arquivos Comuns"],
        Subtree,
        SharedComponent,
        DoNotModify,
        "Arquivos compartilhados entre programas",
    ),
    r(
        &["Program Files (x86)", "Arquivos Comuns"],
        Subtree,
        SharedComponent,
        DoNotModify,
        "Arquivos compartilhados entre programas",
    ),
    r(
        &["ProgramData"],
        Node,
        System,
        Protected,
        "Dados dos programas",
    ),
    r(
        &["ProgramData", "Microsoft"],
        Subtree,
        System,
        Protected,
        "Dados do Windows",
    ),
    r(
        &["ProgramData", "Package Cache"],
        Subtree,
        SharedComponent,
        DoNotModify,
        "Cópias dos instaladores (usadas para reparar e desinstalar)",
    ),
    r(&["Users"], Node, System, Protected, "Pasta dos usuários"),
    r(
        &["Users", "Public"],
        Subtree,
        System,
        Protected,
        "Pasta pública dos usuários",
    ),
    r(
        &["Users", "Default"],
        Subtree,
        System,
        Protected,
        "Modelo de novos usuários",
    ),
    r(
        &["Users", "Default User"],
        Subtree,
        System,
        Protected,
        "Atalho do sistema",
    ),
    r(
        &["Users", "All Users"],
        Subtree,
        System,
        Protected,
        "Atalho do sistema",
    ),
];

/// Componentes do Windows dentro das pastas de programas.
pub const WINDOWS_PROGRAMS: &[&str] = &[
    "Windows Defender",
    "Windows Defender Advanced Threat Protection",
    "Windows Mail",
    "Windows Media Player",
    "Windows NT",
    "Windows Photo Viewer",
    "Windows Portable Devices",
    "Windows Security",
    "Windows Sidebar",
    "WindowsPowerShell",
    "Internet Explorer",
    "Microsoft Update Health Tools",
    "Reference Assemblies",
    "Uninstall Information",
];

fn claim(idx: &Index, node: NodeId, scope: Scope, c: Category, s: Safety, what: &str) -> Claim {
    Claim {
        node,
        scope,
        category: c,
        safety: s,
        owner: None,
        evidence: Evidence {
            layer: Layer::BuiltIn,
            confidence: Confidence::High,
            what: what.to_owned(),
            source: format!("proteção embutida: {}", idx.path(node, '\\')),
        },
    }
}

/// Alegações das proteções embutidas para o índice.
pub fn claims(idx: &Index, ctx: &Context) -> Vec<Claim> {
    let mut out = Vec::new();
    if !ctx.volume_root {
        return out;
    }
    let mut apply = |rules: &[Rule]| {
        for rule in rules {
            if let Some(n) = idx.lookup(rule.path.iter().copied()) {
                out.push(claim(
                    idx,
                    n,
                    rule.scope,
                    rule.category,
                    rule.safety,
                    rule.what,
                ));
            }
        }
    };
    apply(ANY_VOLUME);
    if !ctx.system_volume {
        return out;
    }
    apply(SYSTEM_VOLUME);
    for pf in ["Program Files", "Program Files (x86)"] {
        for name in WINDOWS_PROGRAMS {
            if let Some(n) = idx.lookup([pf, name]) {
                out.push(claim(
                    idx,
                    n,
                    Subtree,
                    System,
                    Protected,
                    "Componente do Windows",
                ));
            }
        }
    }
    if let Some(users) = idx.lookup(["Users"]) {
        let me = ctx.current_user.as_deref();
        for p in idx.children(users) {
            let name = idx.name(p);
            if !idx.is_dir(p)
                || ["Public", "Default", "Default User", "All Users"]
                    .iter()
                    .any(|s| s.eq_ignore_ascii_case(name))
            {
                continue;
            }
            if me.is_some_and(|m| m.eq_ignore_ascii_case(name)) {
                out.push(claim(
                    idx,
                    p,
                    Subtree,
                    UserData,
                    Safety::Review,
                    "Sua pasta de usuário",
                ));
                if let Some(a) = idx.find_child(p, "AppData") {
                    out.push(claim(
                        idx,
                        a,
                        Subtree,
                        UserData,
                        DoNotModify,
                        "Configurações e dados dos seus aplicativos",
                    ));
                }
                for f in idx.children(p) {
                    if idx.name(f).to_ascii_uppercase().starts_with("NTUSER.") {
                        out.push(claim(
                            idx,
                            f,
                            Node,
                            System,
                            Protected,
                            "Registro do Windows do seu usuário",
                        ));
                    }
                }
            } else {
                out.push(claim(
                    idx,
                    p,
                    Subtree,
                    System,
                    Protected,
                    "Perfil de outro usuário",
                ));
            }
        }
    }
    out
}
