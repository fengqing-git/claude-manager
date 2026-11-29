//! How a chooser call ends, and when it may be answered. Claude Desktop takes a cancel that
//! comes back within ~300 ms for a picker that never opened and offers to restart into GTK's
//! own; so a cancel or failure never comes back sooner than [`CANCEL_FLOOR`] after the call.

use std::time::{Duration, Instant};

pub(crate) const CANCEL_FLOOR: Duration = Duration::from_millis(500);

/// The portal's response codes.
pub(crate) const RESPONSE_SUCCESS: u32 = 0;
pub(crate) const RESPONSE_CANCELLED: u32 = 1;
pub(crate) const RESPONSE_ENDED: u32 = 2;

/// How a folder chooser ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Outcome {
    /// Linux paths of existing folders; never empty.
    Chosen(Vec<String>),
    /// The person cancelled, or nothing they chose exists in Linux.
    Cancelled,
    /// The app withdrew the request (`Request.Close`).
    Closed,
    /// Refused or broken off: busy, the session ended, or a failure here.
    Ended,
}

impl Outcome {
    pub fn response(&self) -> u32 {
        match self {
            Self::Chosen(_) => RESPONSE_SUCCESS,
            Self::Cancelled => RESPONSE_CANCELLED,
            Self::Closed | Self::Ended => RESPONSE_ENDED,
        }
    }

    pub fn is_cancel(&self) -> bool {
        !matches!(self, Self::Chosen(_) | Self::Closed)
    }
}

/// How long to hold an answer that arrived at `now` for a call that arrived at `arrived`:
/// a cancel waits for the floor, anything else goes at once.
pub(crate) fn hold(is_cancel: bool, arrived: Instant, now: Instant) -> Duration {
    if is_cancel {
        (arrived + CANCEL_FLOOR).saturating_duration_since(now)
    } else {
        Duration::ZERO
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quick_cancel_waits_for_the_floor() {
        let arrived = Instant::now();
        let now = arrived + Duration::from_millis(120);
        assert_eq!(hold(true, arrived, now), Duration::from_millis(380));
        assert_eq!(hold(true, arrived, arrived), CANCEL_FLOOR);
    }

    #[test]
    fn a_late_cancel_and_any_choice_go_at_once() {
        let arrived = Instant::now();
        let late = arrived + Duration::from_secs(4);
        assert_eq!(hold(true, arrived, late), Duration::ZERO);
        assert_eq!(hold(false, arrived, arrived), Duration::ZERO);
    }

    #[test]
    fn the_apps_own_close_is_not_a_cancel() {
        assert!(Outcome::Cancelled.is_cancel());
        assert!(Outcome::Ended.is_cancel());
        assert!(!Outcome::Closed.is_cancel());
        assert!(!Outcome::Chosen(vec!["/srv".into()]).is_cancel());
        assert_eq!(Outcome::Chosen(vec!["/srv".into()]).response(), 0);
        assert_eq!(Outcome::Cancelled.response(), 1);
        assert_eq!(Outcome::Closed.response(), 2);
        assert_eq!(Outcome::Ended.response(), 2);
    }
}
