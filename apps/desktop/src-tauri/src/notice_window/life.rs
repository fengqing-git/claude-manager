//! How long the notice window's page is there. It is made for the first card and closed a while
//! after the last one, since a page nobody needs is memory held for nothing. One that does not
//! come up is closed too, and tried again only after a pause.

use std::time::{Duration, Instant};

/// A page without a card this long is closed. The next card would have to wait for a new one.
const IDLE: Duration = Duration::from_secs(60);
/// A page that has said nothing by then is not coming.
const PATIENCE: Duration = Duration::from_secs(10);
/// Between one that failed and the next try.
const RETRY_AFTER: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Deed {
    Make,
    Close,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Life {
    /// There is no window.
    #[default]
    None,
    /// The window is being made, or its page has not said anything yet.
    Coming { since: Instant },
    /// The page is there; since when it has had no card to show.
    There { idle_since: Option<Instant> },
    /// The last one failed.
    Resting { since: Instant },
}

impl Life {
    /// What to do about the window now, taken as done: whether there are notices, and whether a
    /// new window would be seen.
    pub(super) fn step(&mut self, is_wanted: bool, may_come: bool, at: Instant) -> Option<Deed> {
        match *self {
            Self::Resting { since } if at.duration_since(since) < RETRY_AFTER => None,
            Self::None | Self::Resting { .. } if is_wanted && may_come => {
                *self = Self::Coming { since: at };
                Some(Deed::Make)
            }
            Self::None | Self::Resting { .. } => {
                *self = Self::None;
                None
            }
            Self::Coming { since } if at.duration_since(since) >= PATIENCE => {
                *self = Self::Resting { since: at };
                Some(Deed::Close)
            }
            Self::Coming { .. } => None,
            Self::There { .. } if is_wanted => {
                *self = Self::There { idle_since: None };
                None
            }
            Self::There { idle_since: None } => {
                *self = Self::There {
                    idle_since: Some(at),
                };
                None
            }
            Self::There {
                idle_since: Some(since),
            } if at.duration_since(since) >= IDLE => {
                *self = Self::None;
                Some(Deed::Close)
            }
            Self::There { .. } => None,
        }
    }

    /// The page has drawn what it has.
    pub(super) fn arrived(&mut self) {
        if matches!(self, Self::Coming { .. }) {
            *self = Self::There { idle_since: None };
        }
    }

    /// The page loads again, as after it crashed.
    pub(super) fn started_again(&mut self, at: Instant) {
        if self.is_there() {
            *self = Self::Coming { since: at };
        }
    }

    /// The window could not be made, or went by itself.
    pub(super) fn failed(&mut self, at: Instant) {
        *self = Self::Resting { since: at };
    }

    /// Whether there is a window, or one is being made.
    pub(super) fn is_there(self) -> bool {
        matches!(self, Self::Coming { .. } | Self::There { .. })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn after(start: Instant, seconds: u64) -> Instant {
        start + Duration::from_secs(seconds)
    }

    #[test]
    fn a_page_is_made_for_the_first_card_and_goes_a_while_after_the_last() {
        let start = Instant::now();
        let mut life = Life::default();
        assert_eq!(life.step(false, true, start), None);
        assert_eq!(life, Life::None);
        assert_eq!(life.step(true, true, start), Some(Deed::Make));
        assert_eq!(
            life.step(true, true, after(start, 1)),
            None,
            "it is on its way"
        );
        life.arrived();
        assert_eq!(life.step(true, true, after(start, 500)), None);
        assert_eq!(life.step(false, true, after(start, 501)), None);
        assert_eq!(life.step(false, true, after(start, 560)), None);
        assert_eq!(life.step(false, true, after(start, 561)), Some(Deed::Close));
        assert!(!life.is_there());
        assert_eq!(life.step(true, true, after(start, 562)), Some(Deed::Make));
    }

    #[test]
    fn a_page_is_not_made_while_nobody_would_see_it_but_stays_when_it_is_there() {
        let start = Instant::now();
        let mut life = Life::default();
        assert_eq!(life.step(true, false, start), None);
        assert_eq!(life.step(true, true, after(start, 100)), Some(Deed::Make));
        life.arrived();
        assert_eq!(life.step(true, false, after(start, 101)), None);
        assert_eq!(life.step(true, false, after(start, 900)), None);
        assert!(life.is_there());
    }

    #[test]
    fn another_card_in_time_keeps_the_page() {
        let start = Instant::now();
        let mut life = Life::There { idle_since: None };
        assert_eq!(life.step(false, true, start), None);
        assert_eq!(life.step(true, true, after(start, 59)), None);
        assert_eq!(life.step(false, true, after(start, 60)), None);
        assert_eq!(life.step(false, true, after(start, 119)), None);
        assert_eq!(life.step(false, true, after(start, 120)), Some(Deed::Close));
    }

    #[test]
    fn a_page_that_does_not_come_up_is_tried_again_after_a_pause() {
        let start = Instant::now();
        let mut life = Life::default();
        life.step(true, true, start);
        assert_eq!(life.step(true, true, after(start, 9)), None);
        assert_eq!(life.step(true, true, after(start, 10)), Some(Deed::Close));
        assert_eq!(life.step(true, true, after(start, 39)), None);
        assert_eq!(life.step(true, true, after(start, 40)), Some(Deed::Make));
        // Its window could not even be made.
        life.failed(after(start, 41));
        assert_eq!(life.step(true, true, after(start, 70)), None);
        assert_eq!(life.step(false, true, after(start, 71)), None);
        assert_eq!(life, Life::None);
    }

    #[test]
    fn a_page_that_loads_again_has_as_long_as_the_first_time() {
        let start = Instant::now();
        let mut life = Life::There { idle_since: None };
        life.started_again(start);
        assert_eq!(life.step(true, true, after(start, 9)), None);
        life.arrived();
        assert_eq!(life.step(true, true, after(start, 11)), None);
        life.started_again(after(start, 20));
        assert_eq!(life.step(true, true, after(start, 30)), Some(Deed::Close));
        // One that is gone does not load.
        life.started_again(after(start, 31));
        assert!(!life.is_there());
    }
}
