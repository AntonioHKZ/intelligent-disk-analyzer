//! Planejador de transferências (Fase 6, etapa 1; ADR 0016, proposto): para um
//! item grande, as unidades onde ele caberia e o caminho oficial do dono. Só
//! lê; nada é copiado nem movido.

use ida_identify::games::Launcher;
use ida_scan::storage::MediaKind;

use crate::drives::Drive;

/// Folga exigida no destino, além do tamanho do item.
pub const MARGIN_PERCENT: u64 = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub letter: char,
    pub free: u64,
    /// Cabe com a folga, em NTFS, numa unidade fixa.
    pub fits: bool,
    /// Por que não serve, ou um aviso (HD lento).
    pub note: Option<String>,
    pub media: MediaKind,
}

/// As outras unidades, da melhor para a pior: as que servem primeiro, SSD
/// antes de HD, mais espaço livre antes.
pub fn destinations(
    size: u64,
    from: char,
    from_media: MediaKind,
    drives: &[Drive],
) -> Vec<Destination> {
    let need = size + size * MARGIN_PERCENT / 100;
    let mut out: Vec<Destination> = drives
        .iter()
        .filter(|d| !d.letter.eq_ignore_ascii_case(&from))
        .map(|d| {
            let note = if d.removable {
                Some(
                    "unidade removível: jogos e programas precisam de uma unidade fixa".to_string(),
                )
            } else if !d.filesystem.eq_ignore_ascii_case("NTFS") {
                Some(format!(
                    "{}: sem as permissões e os recursos do NTFS",
                    d.filesystem
                ))
            } else if d.free < need {
                Some(format!(
                    "falta espaço (precisa de {MARGIN_PERCENT}% de folga)"
                ))
            } else if from_media == MediaKind::Ssd && d.media == MediaKind::Hdd {
                Some("vai carregar mais devagar que no SSD".to_string())
            } else {
                None
            };
            let fits = !d.removable && d.filesystem.eq_ignore_ascii_case("NTFS") && d.free >= need;
            Destination {
                letter: d.letter,
                free: d.free,
                fits,
                note,
                media: d.media,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        b.fits
            .cmp(&a.fits)
            .then((a.media == MediaKind::Hdd).cmp(&(b.media == MediaKind::Hdd)))
            .then(b.free.cmp(&a.free))
    });
    out
}

/// Como o dono muda o item de lugar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flow {
    /// O launcher tem "mover".
    Official,
    /// Não tem: desinstalar e instalar de novo na outra unidade.
    Reinstall,
    /// O launcher acha uma pasta já copiada (depende da cópia verificada, ADR 0016).
    Locate,
}

/// O caminho oficial de cada launcher, em passos para o usuário.
pub fn flow(l: Launcher) -> (Flow, &'static [&'static str]) {
    match l {
        Launcher::Steam => (
            Flow::Official,
            &[
                "Abra o Steam → Configurações → Armazenamento.",
                "Se a outra unidade não aparece, use \"Adicionar unidade\" para criar uma biblioteca nela.",
                "Na unidade atual, marque o jogo e clique em \"Mover\"; escolha a outra unidade.",
            ],
        ),
        Launcher::Xbox => (
            Flow::Official,
            &[
                "Abra o app Xbox → Biblioteca → o jogo → ⋯ → Gerenciar.",
                "Na aba Arquivos, clique em \"Mover\" e escolha a outra unidade.",
            ],
        ),
        Launcher::Epic => (
            Flow::Reinstall,
            &[
                "Abra a Epic Games → Biblioteca → o jogo → ⋯ → Gerenciar.",
                "Se houver a opção \"Mover\", use-a. Senão, desinstale e instale de novo escolhendo a outra unidade.",
            ],
        ),
        Launcher::Gog => (
            Flow::Locate,
            &[
                "O GOG Galaxy não move jogos. Desinstale e instale de novo escolhendo a outra unidade,",
                "ou deixe o app copiar e conferir a pasta (botão abaixo) e use \"Importar pasta\" no GOG Galaxy.",
            ],
        ),
        Launcher::BattleNet => (
            Flow::Locate,
            &[
                "O Battle.net não move jogos. Desinstale e instale de novo escolhendo a outra unidade,",
                "ou deixe o app copiar e conferir a pasta (botão abaixo) e use \"Localizar o jogo\" no Battle.net.",
            ],
        ),
        Launcher::Ea => (
            Flow::Locate,
            &[
                "O EA app não move jogos. Desinstale e instale de novo escolhendo a outra unidade,",
                "ou deixe o app copiar e conferir a pasta (botão abaixo) e use \"Localizar jogo\" no EA app.",
            ],
        ),
        Launcher::Riot | Launcher::Ubisoft | Launcher::Amazon | Launcher::Itch => (
            Flow::Reinstall,
            &["Este launcher não move jogos: desinstale pelo launcher e instale de novo escolhendo a outra unidade."],
        ),
    }
}

/// Pastas do Windows que o próprio Windows sabe mudar de unidade (aba "Local"
/// das propriedades): (nome, onde está agora). Só lê.
pub fn known_folders() -> Vec<(&'static str, String)> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Com::CoTaskMemFree;
        use windows_sys::Win32::UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
            FOLDERID_Pictures, FOLDERID_Videos, SHGetKnownFolderPath,
        };
        let lista = [
            ("Área de Trabalho", FOLDERID_Desktop),
            ("Documentos", FOLDERID_Documents),
            ("Downloads", FOLDERID_Downloads),
            ("Imagens", FOLDERID_Pictures),
            ("Músicas", FOLDERID_Music),
            ("Vídeos", FOLDERID_Videos),
        ];
        lista
            .iter()
            .filter_map(|(nome, id)| {
                let mut p: windows_sys::core::PWSTR = std::ptr::null_mut();
                // SAFETY: GUID válido; o Windows aloca o texto, liberado abaixo.
                let hr = unsafe { SHGetKnownFolderPath(id, 0, std::ptr::null_mut(), &mut p) };
                let texto = (hr == 0 && !p.is_null()).then(|| {
                    // SAFETY: texto terminado em zero devolvido pelo Windows.
                    let n = (0..).take_while(|&i| unsafe { *p.add(i) } != 0).count();
                    String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(p, n) })
                });
                // SAFETY: libera o que o Windows alocou (nulo é aceito).
                unsafe { CoTaskMemFree(p as *const _) };
                texto.map(|t| (*nome, t))
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

/// Como mudar uma pasta do Windows de unidade, pelo próprio Windows.
pub const KNOWN_FOLDER_STEPS: &[&str] = &[
    "No Explorador de Arquivos, clique com o botão direito na pasta → Propriedades.",
    "Na aba \"Local\", clique em \"Mover…\" e escolha uma pasta vazia na outra unidade (por exemplo, D:\\Vídeos).",
    "Clique em \"Aplicar\" e responda \"Sim\" para o Windows mover os arquivos.",
];
