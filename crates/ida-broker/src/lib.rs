//! Auxiliar privilegiado, efêmero e somente leitura (ADR 0002 e 0011).
//!
//! - `protocol`: mensagens e quadros, sem I/O.
//! - `session` (núcleo): cria o pipe, inicia o auxiliar e faz pedidos.
//! - `server` (auxiliar): conecta, prova o segredo e atende a lista fechada de pedidos.

pub mod protocol;

#[cfg(windows)]
mod guarded;
#[cfg(windows)]
pub mod server;
#[cfg(windows)]
pub mod session;
#[cfg(windows)]
pub mod trust;
