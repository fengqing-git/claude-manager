//! When Google Chrome is given a page, or is launched again to show a window. A launch while
//! it runs hands the pages to it as new tabs; a bare one opens another window, so there is one
//! only when no window is left. While it starts, nothing is launched beside it: two starts
//! would race for the profile, and the loser's hand-over opens a window nobody asked for.

use std::time::{Duration, Instant};

/// A start that shows no window for this long no longer holds anything back.
pub(crate) const START_PATIENCE: Duration = Duration::from_secs(20);
/// Pages waiting for a start; this computer queues fewer.
pub(crate) const MAX_HELD_PAGES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Phase {
    #[default]
    NotLaunched,
    Starting(Instant),
    Up,
}

/// What a request to show the app does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Show {
    /// A window is there: ask for it to come forward.
    Raise,
    /// No window: a launch opens one, or starts the app again after it quit.
    Launch,
    /// It is about to open a window by itself.
    Wait,
}

#[derive(Debug, Default)]
pub(crate) struct ChromePages {
    held: Vec<String>,
    phase: Phase,
}

impl ChromePages {
    /// A page to open: given back when it goes to the app now, kept otherwise. One more than
    /// can be kept is dropped.
    pub fn offer(&mut self, url: String) -> Option<String> {
        if self.phase == Phase::Up {
            return Some(url);
        }
        if self.held.len() < MAX_HELD_PAGES {
            self.held.push(url);
        } else {
            eprintln!("cm-desktop-display: too many pages waiting; dropping one");
        }
        None
    }

    /// The app is being started (the first time, or again after it quit): the pages for its
    /// command line.
    pub fn started(&mut self, now: Instant) -> Vec<String> {
        self.phase = Phase::Starting(now);
        std::mem::take(&mut self.held)
    }

    /// Looked at during a start: once a window shows, or the patience is over, the start is
    /// done and the pages that arrived meanwhile are to be opened. `None` while it goes on.
    pub fn settle(&mut self, has_window: bool, now: Instant) -> Option<Vec<String>> {
        if let Phase::Starting(since) = self.phase
            && !has_window
            && now.saturating_duration_since(since) < START_PATIENCE
        {
            return None;
        }
        self.phase = Phase::Up;
        Some(std::mem::take(&mut self.held))
    }

    pub fn show(&self, has_window: bool) -> Show {
        match (has_window, self.phase) {
            (true, _) => Show::Raise,
            (false, Phase::Up) => Show::Launch,
            (false, Phase::NotLaunched | Phase::Starting(_)) => Show::Wait,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(n: usize) -> String {
        format!("https://example.com/{n}")
    }

    #[test]
    fn pages_before_the_launch_are_its_arguments_once() {
        let now = Instant::now();
        let mut pages = ChromePages::default();
        assert_eq!(pages.offer(page(1)), None);
        assert_eq!(pages.offer(page(2)), None);
        assert_eq!(pages.started(now), [page(1), page(2)]);
        assert_eq!(pages.settle(true, now), Some(Vec::new()));
    }

    #[test]
    fn pages_during_a_start_wait_for_the_first_window() {
        let now = Instant::now();
        let mut pages = ChromePages::default();
        assert!(pages.started(now).is_empty());
        assert_eq!(pages.offer(page(1)), None);
        assert_eq!(pages.settle(false, now + Duration::from_secs(1)), None);
        assert_eq!(
            pages.settle(true, now + Duration::from_secs(2)),
            Some(vec![page(1)])
        );
        assert_eq!(pages.offer(page(2)), Some(page(2)), "up: straight to it");
    }

    #[test]
    fn a_start_without_a_window_does_not_hold_pages_for_ever() {
        let now = Instant::now();
        let mut pages = ChromePages::default();
        pages.started(now);
        pages.offer(page(1));
        assert_eq!(
            pages.settle(false, now + START_PATIENCE),
            Some(vec![page(1)])
        );
        assert_eq!(pages.show(false), Show::Launch);
    }

    #[test]
    fn never_opens_a_window_while_there_is_one_or_one_is_coming() {
        let now = Instant::now();
        let mut pages = ChromePages::default();
        assert_eq!(pages.show(false), Show::Wait);
        pages.started(now);
        assert_eq!(pages.show(false), Show::Wait);
        assert_eq!(pages.show(true), Show::Raise);
        pages.settle(true, now);
        assert_eq!(pages.show(true), Show::Raise);
        assert_eq!(pages.show(false), Show::Launch);
    }

    #[test]
    fn a_second_start_holds_pages_again() {
        let now = Instant::now();
        let mut pages = ChromePages::default();
        pages.started(now);
        pages.settle(true, now);
        pages.started(now);
        assert_eq!(pages.offer(page(1)), None);
        assert_eq!(pages.show(false), Show::Wait);
    }

    #[test]
    fn keeps_a_bounded_number_of_pages() {
        let mut pages = ChromePages::default();
        for n in 0..MAX_HELD_PAGES + 3 {
            assert_eq!(pages.offer(page(n)), None);
        }
        let held = pages.started(Instant::now());
        assert_eq!(held.len(), MAX_HELD_PAGES);
        assert_eq!(held[0], page(0));
    }
}
