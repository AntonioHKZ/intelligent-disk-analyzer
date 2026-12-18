//! O snapshot salvo ainda representa o volume? (Decisão "reusar ou reler".)
//!
//! Compara a posição do USN Journal guardada no snapshot com a atual. Sem
//! administrador só dá para saber se o diário avançou e quanto (em bytes de
//! registros); com o `ida-broker`, `LerUsn` diz quais arquivos mudaram.
//!
//! Medido em C: (Windows 11, ocioso): o diário avança ~600 registros por
//! minuto (logs, temporários), então "igual" é raro no volume do sistema;
//! volumes de dados podem nem ter diário (D: não tem).

/// Situação de um snapshot diante do volume atual.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Freshness {
    /// Nada foi registrado no diário desde o snapshot: pode ser reusado como está.
    Unchanged,
    /// Houve alterações; `journal_bytes` é o volume de registros escritos desde então.
    Changed { journal_bytes: u64 },
    /// O diário não cobre mais o intervalo: só uma nova análise é confiável.
    Stale(StaleReason),
    /// Não há como saber (snapshot sem posição ou volume sem diário).
    Unknown(UnknownReason),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StaleReason {
    JournalRecreated,
    JournalTruncated,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnknownReason {
    SnapshotWithoutPosition,
    VolumeWithoutJournal,
}

impl Freshness {
    /// Precisa ler o volume de novo para ter totais exatos?
    pub fn needs_rescan(self) -> bool {
        self != Freshness::Unchanged
    }

    pub fn describe(self) -> String {
        match self {
            Freshness::Unchanged => "igual ao volume: pode ser reusado".into(),
            Freshness::Changed { journal_bytes } => format!(
                "o volume mudou desde então (~{} registros no diário)",
                journal_bytes.div_ceil(100)
            ),
            Freshness::Stale(StaleReason::JournalRecreated) => {
                "o diário foi recriado: é preciso analisar de novo".into()
            }
            Freshness::Stale(StaleReason::JournalTruncated) => {
                "o diário já descartou parte das alterações: é preciso analisar de novo".into()
            }
            Freshness::Unknown(UnknownReason::SnapshotWithoutPosition) => {
                "o snapshot não guardou a posição do diário".into()
            }
            Freshness::Unknown(UnknownReason::VolumeWithoutJournal) => {
                "o volume não tem diário de alterações".into()
            }
        }
    }
}

/// Posição do diário: identificador, primeiro USN disponível e próximo USN.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Position {
    pub journal_id: u64,
    pub first_usn: i64,
    pub next_usn: i64,
}

/// Decide a partir da posição salva (identificador, próximo USN) e da atual.
pub fn assess(saved: Option<(u64, i64)>, now: Option<Position>) -> Freshness {
    let Some((id, next)) = saved else {
        return Freshness::Unknown(UnknownReason::SnapshotWithoutPosition);
    };
    let Some(now) = now else {
        return Freshness::Unknown(UnknownReason::VolumeWithoutJournal);
    };
    if now.journal_id != id {
        return Freshness::Stale(StaleReason::JournalRecreated);
    }
    if next < now.first_usn {
        return Freshness::Stale(StaleReason::JournalTruncated);
    }
    match now.next_usn.cmp(&next) {
        std::cmp::Ordering::Equal => Freshness::Unchanged,
        std::cmp::Ordering::Greater => Freshness::Changed {
            journal_bytes: (now.next_usn - next) as u64,
        },
        // O diário "voltou" com o mesmo identificador: não confiável.
        std::cmp::Ordering::Less => Freshness::Stale(StaleReason::JournalRecreated),
    }
}

/// Avalia um snapshot salvo contra o volume que contém `root` (sem administrador).
#[cfg(windows)]
pub fn assess_volume(saved: Option<(u64, i64)>, root: &std::path::Path) -> Freshness {
    let now = crate::usn::journal_position(root).map(|p| Position {
        journal_id: p.journal_id,
        first_usn: p.first_usn,
        next_usn: p.next_usn,
    });
    assess(saved, now)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: Position = Position {
        journal_id: 7,
        first_usn: 1_000,
        next_usn: 5_000,
    };

    #[test]
    fn decides_reuse_or_rescan() {
        assert_eq!(assess(Some((7, 5_000)), Some(NOW)), Freshness::Unchanged);
        assert!(!Freshness::Unchanged.needs_rescan());
        assert_eq!(
            assess(Some((7, 4_000)), Some(NOW)),
            Freshness::Changed {
                journal_bytes: 1_000
            }
        );
        assert_eq!(
            assess(Some((8, 5_000)), Some(NOW)),
            Freshness::Stale(StaleReason::JournalRecreated)
        );
        assert_eq!(
            assess(Some((7, 500)), Some(NOW)),
            Freshness::Stale(StaleReason::JournalTruncated)
        );
        assert_eq!(
            assess(Some((7, 9_000)), Some(NOW)),
            Freshness::Stale(StaleReason::JournalRecreated)
        );
        assert_eq!(
            assess(None, Some(NOW)),
            Freshness::Unknown(UnknownReason::SnapshotWithoutPosition)
        );
        assert_eq!(
            assess(Some((7, 5_000)), None),
            Freshness::Unknown(UnknownReason::VolumeWithoutJournal)
        );
        for f in [
            Freshness::Changed { journal_bytes: 1 },
            Freshness::Stale(StaleReason::JournalTruncated),
            Freshness::Unknown(UnknownReason::VolumeWithoutJournal),
        ] {
            assert!(f.needs_rescan());
            assert!(!f.describe().is_empty());
        }
    }
}
