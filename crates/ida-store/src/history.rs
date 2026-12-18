//! Histórico de uso por unidade: uma linha por análise concluída, para o
//! gráfico "uso no tempo" do Painel.
//!
//! Arquivo `historico/<volume>.csv`, texto:
//! ```text
//! unix,usado,total,entradas
//! 1765512000,660000000000,1000000000000,1970052
//! ```
//! Linhas que não se entendem são ignoradas na leitura (arquivo editado à mão
//! ou de outra versão); o histórico guarda só os `MAX_POINTS` mais recentes.

use std::path::PathBuf;

use crate::snapshot::volume_key;
use crate::{DataDir, StoreError};

/// Pontos guardados por unidade (cerca de um ano com uma análise por dia).
pub const MAX_POINTS: usize = 400;
const HEADER: &str = "unix,usado,total,entradas";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    /// Segundos Unix (UTC) do fim da análise.
    pub unix: u64,
    /// Espaço usado na unidade (total − livre), em bytes.
    pub used: u64,
    pub total: u64,
    /// Itens encontrados na análise.
    pub entries: u64,
}

fn rel(root: &str) -> PathBuf {
    PathBuf::from("historico").join(format!("{}.csv", volume_key(root)))
}

/// Interpreta o arquivo; ignora linhas inválidas e devolve em ordem de data.
pub fn parse(text: &str) -> Vec<Point> {
    let mut v: Vec<Point> = text
        .lines()
        .filter_map(|l| {
            let mut f = l.trim().split(',').map(|x| x.trim().parse::<u64>());
            let p = Point {
                unix: f.next()?.ok()?,
                used: f.next()?.ok()?,
                total: f.next()?.ok()?,
                entries: f.next()?.ok()?,
            };
            (f.next().is_none() && p.used <= p.total).then_some(p)
        })
        .collect();
    v.sort_by_key(|p| p.unix);
    v
}

/// Texto do arquivo com os `MAX_POINTS` pontos mais recentes.
pub fn format(points: &[Point]) -> String {
    let start = points.len().saturating_sub(MAX_POINTS);
    let mut s = String::from(HEADER);
    s.push('\n');
    for p in &points[start..] {
        s.push_str(&format!(
            "{},{},{},{}\n",
            p.unix, p.used, p.total, p.entries
        ));
    }
    s
}

/// Histórico da raiz `root` (vazio se ainda não houver).
pub fn load(dir: &DataDir, root: &str) -> Result<Vec<Point>, StoreError> {
    match dir.read(&rel(root)) {
        Ok(b) => Ok(parse(&String::from_utf8_lossy(&b))),
        Err(StoreError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

/// Acrescenta um ponto e regrava o arquivo de forma atômica.
pub fn append(dir: &DataDir, root: &str, p: Point) -> Result<(), StoreError> {
    if p.used > p.total {
        return Err(StoreError::Invalid("usado maior que o total".into()));
    }
    let mut v = load(dir, root)?;
    v.push(p);
    v.sort_by_key(|p| p.unix);
    dir.write(&rel(root), format(&v).as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(unix: u64, used: u64) -> Point {
        Point {
            unix,
            used,
            total: 1_000,
            entries: 7,
        }
    }

    #[test]
    fn round_trip_and_order() {
        let v = vec![pt(30, 500), pt(10, 400)];
        let t = format(&v);
        assert!(t.starts_with("unix,usado,total,entradas\n"));
        assert_eq!(parse(&t), vec![pt(10, 400), pt(30, 500)]);
    }

    #[test]
    fn bad_lines_are_skipped() {
        let t = "unix,usado,total,entradas\n10,1,1000,7\nlixo\n20,2,1000\n30,2,1000,7,9\n\
                 40,2000,1000,7\n-5,1,1000,7\n 50 , 3 , 1000 , 7 \n";
        assert_eq!(parse(t), vec![pt(10, 1), pt(50, 3)]);
    }

    #[test]
    fn keeps_only_the_latest() {
        let v: Vec<Point> = (0..MAX_POINTS as u64 + 25).map(|i| pt(i, i)).collect();
        let back = parse(&format(&v));
        assert_eq!(back.len(), MAX_POINTS);
        assert_eq!(back[0].unix, 25);
    }
}
