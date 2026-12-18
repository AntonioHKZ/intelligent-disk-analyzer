//! Decodificação de listas de execução de atributos não residentes.

use crate::NtfsError;

/// Trecho contíguo de clusters. `lcn == None` indica trecho esparso (sem disco).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Run {
    pub lcn: Option<u64>,
    pub clusters: u64,
}

/// Decodifica uma runlist. Cada execução começa com um byte de cabeçalho:
/// nibble baixo = bytes do comprimento, nibble alto = bytes do deslocamento
/// (com sinal, relativo ao LCN anterior; 0 = esparso). Termina em `0x00`.
pub fn decode_runlist(data: &[u8]) -> Result<Vec<Run>, NtfsError> {
    let mut runs = Vec::new();
    let mut pos = 0usize;
    let mut lcn: i64 = 0;
    loop {
        let h = *data.get(pos).ok_or(NtfsError::BadRunlist)?;
        if h == 0 {
            break;
        }
        pos += 1;
        let len_sz = (h & 0x0F) as usize;
        let off_sz = (h >> 4) as usize;
        if len_sz == 0 || len_sz > 8 || off_sz > 8 {
            return Err(NtfsError::BadRunlist);
        }
        let len_bytes = data.get(pos..pos + len_sz).ok_or(NtfsError::BadRunlist)?;
        let clusters = le_unsigned(len_bytes);
        pos += len_sz;
        if clusters == 0 {
            return Err(NtfsError::BadRunlist);
        }
        let run_lcn = if off_sz == 0 {
            None
        } else {
            let off_bytes = data.get(pos..pos + off_sz).ok_or(NtfsError::BadRunlist)?;
            pos += off_sz;
            lcn = lcn
                .checked_add(le_signed(off_bytes))
                .ok_or(NtfsError::BadRunlist)?;
            if lcn < 0 {
                return Err(NtfsError::BadRunlist);
            }
            Some(lcn as u64)
        };
        runs.push(Run {
            lcn: run_lcn,
            clusters,
        });
    }
    Ok(runs)
}

fn le_unsigned(b: &[u8]) -> u64 {
    b.iter()
        .rev()
        .fold(0u64, |acc, &x| (acc << 8) | u64::from(x))
}

fn le_signed(b: &[u8]) -> i64 {
    let mut v = le_unsigned(b) as i64;
    let bits = b.len() * 8;
    if bits < 64 && b.last().is_some_and(|&x| x & 0x80 != 0) {
        v -= 1i64 << bits;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_runs_with_negative_and_sparse() {
        // 0x21: len 1 byte, off 2 bytes. 0x01: esparso. 0x11 com deslocamento negativo.
        let data = [0x21, 0x10, 0x00, 0x01, 0x01, 0x05, 0x11, 0x08, 0xF0, 0x00];
        let r = decode_runlist(&data).unwrap();
        assert_eq!(
            r,
            vec![
                Run {
                    lcn: Some(0x100),
                    clusters: 0x10
                },
                Run {
                    lcn: None,
                    clusters: 5
                },
                Run {
                    lcn: Some(0x100 - 0x10),
                    clusters: 8
                },
            ]
        );
    }

    #[test]
    fn rejects_truncated_and_negative_lcn() {
        assert_eq!(decode_runlist(&[0x21, 0x10]), Err(NtfsError::BadRunlist));
        assert_eq!(
            decode_runlist(&[0x11, 0x01, 0xFF, 0x00]),
            Err(NtfsError::BadRunlist)
        );
        assert_eq!(decode_runlist(&[]), Err(NtfsError::BadRunlist));
        assert_eq!(decode_runlist(&[0x09, 0x00]), Err(NtfsError::BadRunlist));
    }
}
