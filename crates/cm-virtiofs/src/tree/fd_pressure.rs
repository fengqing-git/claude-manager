//! What the log hears about the descriptors Linux holds through open handles: when they come
//! close to the budget, while opens are refused, and when Linux lets enough of them go again.
//! Notes are made under the tree's lock and written to the log after it is released.

use std::time::{Duration, Instant};

/// Share of the budget in use at which the log first hears of it.
const HIGH_PERCENT: usize = 80;
/// Share below which a busy spell counts as over.
const LOW_PERCENT: usize = 50;
/// A long spell at the budget is still heard of this often, between the 1st, 2nd, 4th… refusal.
const REFUSALS_EVERY: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PressureNote {
    High {
        used: usize,
        limit: usize,
        handles: usize,
    },
    Refused {
        refused: u64,
        used: usize,
        limit: usize,
        handles: usize,
    },
    Eased {
        refused: u64,
        used: usize,
        limit: usize,
    },
}

impl PressureNote {
    pub(super) fn log(self) {
        match self {
            Self::High {
                used,
                limit,
                handles,
            } => tracing::warn!(
                used,
                limit,
                handles,
                "Linux holds most of the open files allowed in the shared folders"
            ),
            Self::Refused {
                refused,
                used,
                limit,
                handles,
            } => tracing::warn!(
                refused,
                used,
                fd_limit = limit,
                handles,
                "Linux holds as many files open in the shared folders as allowed; refusing more"
            ),
            Self::Eased {
                refused,
                used,
                limit,
            } => tracing::info!(
                refused,
                used,
                limit,
                "Linux closed enough files in the shared folders again"
            ),
        }
    }
}

/// One busy spell at a time: it starts when use crosses `HIGH_PERCENT` or an open is refused,
/// and ends when use falls below `LOW_PERCENT`.
#[derive(Debug, Default)]
pub(super) struct Pressure {
    is_high: bool,
    refused: u64,
    last_refusal_note: Option<Instant>,
}

impl Pressure {
    /// After a handle came or went: `used` descriptors held of `limit`, by `handles` handles.
    pub(super) fn observe(
        &mut self,
        used: usize,
        limit: usize,
        handles: usize,
    ) -> Option<PressureNote> {
        if !self.is_high && used * 100 >= limit * HIGH_PERCENT {
            self.is_high = true;
            return Some(PressureNote::High {
                used,
                limit,
                handles,
            });
        }
        if self.is_high && used * 100 < limit * LOW_PERCENT {
            let refused = std::mem::take(&mut self.refused);
            self.is_high = false;
            self.last_refusal_note = None;
            return Some(PressureNote::Eased {
                refused,
                used,
                limit,
            });
        }
        None
    }

    /// An open was refused for want of room.
    pub(super) fn refuse(
        &mut self,
        used: usize,
        limit: usize,
        handles: usize,
        now: Instant,
    ) -> Option<PressureNote> {
        self.is_high = true;
        self.refused += 1;
        let is_due = self
            .last_refusal_note
            .is_none_or(|last| now.saturating_duration_since(last) >= REFUSALS_EVERY);
        if !self.refused.is_power_of_two() && !is_due {
            return None;
        }
        self.last_refusal_note = Some(now);
        Some(PressureNote::Refused {
            refused: self.refused,
            used,
            limit,
            handles,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_log_hears_once_when_use_comes_close_to_the_budget() {
        let mut pressure = Pressure::default();
        assert_eq!(pressure.observe(79, 100, 79), None);
        assert_eq!(
            pressure.observe(80, 100, 80),
            Some(PressureNote::High {
                used: 80,
                limit: 100,
                handles: 80
            })
        );
        assert_eq!(pressure.observe(95, 100, 90), None);
        assert_eq!(pressure.observe(60, 100, 60), None, "not yet eased");
        assert_eq!(
            pressure.observe(49, 100, 49),
            Some(PressureNote::Eased {
                refused: 0,
                used: 49,
                limit: 100
            })
        );
        assert!(matches!(
            pressure.observe(85, 100, 85),
            Some(PressureNote::High { .. })
        ));
    }

    #[test]
    fn refusals_are_heard_at_powers_of_two_and_every_ten_minutes_until_use_eases() {
        let mut pressure = Pressure::default();
        let start = Instant::now();
        let heard: Vec<u64> = (0..20)
            .filter_map(|_| match pressure.refuse(100, 100, 100, start) {
                Some(PressureNote::Refused { refused, .. }) => Some(refused),
                _ => None,
            })
            .collect();
        assert_eq!(heard, [1, 2, 4, 8, 16]);
        assert_eq!(
            pressure.refuse(100, 100, 100, start + REFUSALS_EVERY / 2),
            None
        );
        assert!(matches!(
            pressure.refuse(100, 100, 100, start + REFUSALS_EVERY),
            Some(PressureNote::Refused { refused: 22, .. })
        ));
        assert_eq!(pressure.observe(90, 100, 90), None, "already heard of");
        assert_eq!(
            pressure.observe(10, 100, 10),
            Some(PressureNote::Eased {
                refused: 22,
                used: 10,
                limit: 100
            })
        );
        assert!(
            matches!(
                pressure.refuse(100, 100, 100, start + REFUSALS_EVERY),
                Some(PressureNote::Refused { refused: 1, .. })
            ),
            "a new spell counts from one"
        );
    }
}
