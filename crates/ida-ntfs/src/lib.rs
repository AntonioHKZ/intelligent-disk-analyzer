//! Leitura de estruturas do NTFS a partir de bytes: registros da MFT e
//! listas de execução (runlists).
//!
//! Este crate não faz I/O e não usa `unsafe`. Todo acesso a bytes é
//! verificado: entradas corrompidas ou maliciosas produzem `Err`, nunca
//! pânico. Isso importa porque, na Fase 5, partes do app rodam elevadas.

#![forbid(unsafe_code)]

mod bytes;
pub mod layout;
pub mod record;
pub mod runlist;
pub mod usn;

pub use layout::{mft_runlist, Geometry, LayoutError};
pub use record::{parse_record, unnamed_data_runlist, FileName, FileRef, Record};
pub use runlist::{decode_runlist, Run};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NtfsError {
    TooShort,
    /// Assinatura diferente de `FILE` (inclui registros marcados `BAAD`).
    BadSignature,
    /// Sequência de atualização (fixup) não confere: setor rasgado ou corrompido.
    BadFixup,
    BadHeader,
    BadAttribute,
    BadRunlist,
}

impl std::fmt::Display for NtfsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let s = match self {
            NtfsError::TooShort => "registro curto demais",
            NtfsError::BadSignature => "assinatura de registro inválida",
            NtfsError::BadFixup => "sequência de atualização inválida",
            NtfsError::BadHeader => "cabeçalho de registro inválido",
            NtfsError::BadAttribute => "atributo inválido",
            NtfsError::BadRunlist => "lista de execução inválida",
        };
        f.write_str(s)
    }
}

impl std::error::Error for NtfsError {}

/// Atributos de arquivo do Windows relevantes para a análise.
pub mod attr {
    pub const READONLY: u32 = 0x1;
    pub const HIDDEN: u32 = 0x2;
    pub const SYSTEM: u32 = 0x4;
    pub const DIRECTORY: u32 = 0x10;
    pub const SPARSE_FILE: u32 = 0x200;
    pub const REPARSE_POINT: u32 = 0x400;
    pub const COMPRESSED: u32 = 0x800;
    pub const OFFLINE: u32 = 0x1000;
    pub const RECALL_ON_OPEN: u32 = 0x40000;
    pub const RECALL_ON_DATA_ACCESS: u32 = 0x400000;

    /// No `$STANDARD_INFORMATION` gravado em disco, 0x40000 é `FILE_ATTRIBUTE_EA`
    /// (o arquivo tem atributos estendidos), não `RECALL_ON_OPEN`. A API do
    /// Windows não devolve esse bit; quem lê a MFT precisa removê-lo.
    pub const EA_ON_DISK: u32 = 0x40000;

    /// Arquivo cujo conteúdo pode estar só na nuvem. Espera atributos no
    /// significado da API do Windows (veja `from_disk`).
    pub fn is_cloud(a: u32) -> bool {
        a & (OFFLINE | RECALL_ON_OPEN | RECALL_ON_DATA_ACCESS) != 0
    }

    /// Converte atributos lidos do `$STANDARD_INFORMATION` para o significado
    /// que a API do Windows dá a eles.
    pub fn from_disk(a: u32) -> u32 {
        a & !EA_ON_DISK
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn ea_bit_on_disk_is_not_cloud() {
            assert!(!is_cloud(from_disk(EA_ON_DISK | HIDDEN)));
            assert_eq!(from_disk(EA_ON_DISK | HIDDEN), HIDDEN);
            assert!(is_cloud(from_disk(RECALL_ON_DATA_ACCESS)));
            assert!(is_cloud(from_disk(OFFLINE)));
        }
    }
}
