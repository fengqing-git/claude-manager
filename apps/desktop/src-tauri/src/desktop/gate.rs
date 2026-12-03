//! What Linux may do on this computer only right after the person did something in one of the
//! session's windows, while one of them has the focus: put text on the clipboard, open a
//! link, and open or show a file on this computer. Within [`INPUT_WINDOW`] of their last press, key (not a modifier alone) or typed text,
//! and then only a few in a row. It also tells whether a window of the session may take the
//! focus: right after the person used the session.

use std::time::Duration;

use tokio::time::Instant;

use super::bucket::Bucket;

/// How long after the person's last input a copy or a link is still theirs.
const INPUT_WINDOW: Duration = Duration::from_secs(10);

/// Copies in a row, and one more after each interval: as the daemon allows terminals.
const COPY_BURST: u32 = 5;
const COPY_REFILL: Duration = Duration::from_millis(500);
/// Links in a row, and one more after each interval.
const LINK_BURST: u32 = 3;
const LINK_REFILL: Duration = Duration::from_secs(2);
/// Files opened or shown on this computer: a few a minute.
const OPEN_BURST: u32 = 3;
const OPEN_REFILL: Duration = Duration::from_secs(20);
/// How long after the person used the session (input, or opening it) its windows may come
/// forward and take the focus.
const FOCUS_WINDOW: Duration = Duration::from_secs(5);

#[derive(Debug)]
pub(super) struct Intent {
    last_input: Option<Instant>,
    /// The person opened the desktop app (`desktop_open`).
    last_open: Option<Instant>,
    copies: Bucket,
    links: Bucket,
    opens: Bucket,
}

impl Intent {
    pub(super) fn new() -> Self {
        Self {
            last_input: None,
            last_open: None,
            copies: Bucket::new(COPY_BURST, COPY_REFILL),
            links: Bucket::new(LINK_BURST, LINK_REFILL),
            opens: Bucket::new(OPEN_BURST, OPEN_REFILL),
        }
    }

    /// The person pressed something, typed, or pasted.
    pub(super) fn touch(&mut self, now: Instant) {
        self.last_input = Some(now);
    }

    /// The person opened the desktop app.
    pub(super) fn opened(&mut self, now: Instant) {
        self.last_open = Some(now);
    }

    /// What opened the session turns out not to be the person.
    pub(super) fn withdraw_open(&mut self) {
        self.last_open = None;
    }

    /// `is_focused`: one of the session's windows has the focus.
    pub(super) fn allows_copy(&mut self, now: Instant, is_focused: bool) -> bool {
        is_focused && within(self.last_input, now, INPUT_WINDOW) && self.copies.take(now)
    }

    pub(super) fn allows_link(&mut self, now: Instant, is_focused: bool) -> bool {
        is_focused && within(self.last_input, now, INPUT_WINDOW) && self.links.take(now)
    }

    pub(super) fn allows_open(&mut self, now: Instant, is_focused: bool) -> bool {
        is_focused && within(self.last_input, now, INPUT_WINDOW) && self.opens.take(now)
    }

    /// Whether a window may come forward with the focus rather than only ask for attention.
    pub(super) fn allows_focus(&self, now: Instant, is_focused: bool) -> bool {
        is_focused
            || within(self.last_input, now, FOCUS_WINDOW)
            || within(self.last_open, now, FOCUS_WINDOW)
    }
}

fn within(at: Option<Instant>, now: Instant, window: Duration) -> bool {
    at.is_some_and(|at| now.saturating_duration_since(at) <= window)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn refuses_until_the_person_did_something_in_a_focused_window() {
        let mut intent = Intent::new();
        assert!(!intent.allows_copy(Instant::now(), true));
        assert!(!intent.allows_link(Instant::now(), true));
        intent.touch(Instant::now());
        assert!(
            !intent.allows_copy(Instant::now(), false),
            "no window has the focus"
        );
        assert!(!intent.allows_link(Instant::now(), false));
        assert!(intent.allows_copy(Instant::now(), true));
        assert!(intent.allows_link(Instant::now(), true));
    }

    #[tokio::test(start_paused = true)]
    async fn expires_ten_seconds_after_the_last_input() {
        let mut intent = Intent::new();
        intent.touch(Instant::now());
        tokio::time::advance(INPUT_WINDOW).await;
        assert!(intent.allows_copy(Instant::now(), true));
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(!intent.allows_copy(Instant::now(), true));
        assert!(!intent.allows_link(Instant::now(), true));
    }

    #[tokio::test(start_paused = true)]
    async fn allows_a_burst_then_one_per_interval() {
        let mut intent = Intent::new();
        intent.touch(Instant::now());
        for _ in 0..COPY_BURST {
            assert!(intent.allows_copy(Instant::now(), true));
        }
        assert!(!intent.allows_copy(Instant::now(), true));
        tokio::time::advance(COPY_REFILL).await;
        assert!(intent.allows_copy(Instant::now(), true));
        assert!(!intent.allows_copy(Instant::now(), true));
        for _ in 0..LINK_BURST {
            assert!(intent.allows_link(Instant::now(), true));
        }
        assert!(!intent.allows_link(Instant::now(), true));
    }

    #[tokio::test(start_paused = true)]
    async fn lets_windows_take_the_focus_only_right_after_the_person_used_the_session() {
        let mut intent = Intent::new();
        assert!(!intent.allows_focus(Instant::now(), false));
        assert!(intent.allows_focus(Instant::now(), true));
        intent.opened(Instant::now());
        assert!(intent.allows_focus(Instant::now(), false));
        tokio::time::advance(FOCUS_WINDOW * 2).await;
        assert!(!intent.allows_focus(Instant::now(), false));
        intent.touch(Instant::now());
        assert!(intent.allows_focus(Instant::now(), false));
    }
}
