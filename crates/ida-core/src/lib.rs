//! Núcleo da interface (ADR 0012): tudo o que a janela pede passa por aqui,
//! sem Tauri, para poder ser testado diretamente.

pub mod alerts;
pub mod atualizacao;
pub mod conteudo;
pub mod diff;
pub mod drives;
pub mod dups;
pub mod plano;
pub mod rede;
pub mod regras;
pub mod session;
pub mod transfer;
pub mod tree;
pub mod treemap;
pub mod view;
pub mod vivo;
