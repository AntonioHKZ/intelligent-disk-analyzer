//! Executável do auxiliar. Iniciado pelo núcleo; não é para uso direto.

fn main() {
    #[cfg(windows)]
    std::process::exit(ida_broker::server::run(std::env::args().skip(1)));
    #[cfg(not(windows))]
    {
        eprintln!("o ida-broker só existe no Windows");
        std::process::exit(2);
    }
}
