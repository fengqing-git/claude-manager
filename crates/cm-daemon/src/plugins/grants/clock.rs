//! When a granted session's time is up, whatever happens to either of the computer's clocks.

use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use tokio::time::Instant;

/// This moment by both clocks.
#[derive(Debug, Clone, Copy)]
pub(super) struct Now {
    pub(super) steady: Instant,
    pub(super) wall: Timestamp,
}

impl Now {
    pub(super) fn read() -> Self {
        Self {
            steady: Instant::now(),
            wall: Timestamp::now(),
        }
    }
}

/// When something ends, by whichever clock gets there first: the steady one may stand still
/// while the computer sleeps, and the other can be set back.
#[derive(Debug, Clone, Copy)]
pub(super) struct Deadline {
    pub(super) steady: Instant,
    pub(super) wall: Timestamp,
}

impl Deadline {
    pub(super) fn after(length: Duration, now: Now) -> Self {
        let wall = SignedDuration::try_from(length)
            .ok()
            .and_then(|length| now.wall.checked_add(length).ok());
        Self {
            steady: now.steady + length,
            wall: wall.unwrap_or(Timestamp::MAX),
        }
    }

    pub(super) fn is_past(self, now: Now) -> bool {
        now.steady >= self.steady || now.wall >= self.wall
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_deadline_passes_by_whichever_clock_is_first() {
        let start = Now::read();
        let deadline = Deadline::after(Duration::from_secs(60), start);
        let later = |steady: u64, wall: i64| Now {
            steady: start.steady + Duration::from_secs(steady),
            wall: start.wall + SignedDuration::from_secs(wall),
        };
        assert!(!deadline.is_past(later(59, 59)));
        assert!(deadline.is_past(later(60, 0)));
        // The computer slept, and the steady clock stood still.
        assert!(deadline.is_past(later(5, 60)));
        // Somebody set the clock back.
        assert!(deadline.is_past(later(60, -3600)));
        assert!(!deadline.is_past(later(59, -3600)));
    }
}
