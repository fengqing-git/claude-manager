//! What Linux may do on this computer only right after the person did something in one of the
//! session's windows, while one of them has the focus: put text on the clipboard, open a
//! link, and open or show a file on this computer. Within [`INPUT_WINDOW`] of their last press, key (not a modifier alone) or typed text,
//! and then only a few in a row. It also tells whether a window of the session may take the
//! focus: right after the person used the session.
//!
//! In a linked window, whose other end is anybody's program, that is not enough: text goes to
//! the clipboard only right after the person pressed the keys that copy, no file of this
//! computer ever opens, and a window comes forward, or changes in a way that could bring it
//! there, only from another window of the same program, whatever the other end says the person
//! asked for and however late it says so.

use std::time::Duration;

use cm_desktop_wire::WindowAction;
use tokio::time::Instant;

use super::bucket::Bucket;

/// How long after the person's last input a copy or a link is still theirs.
const INPUT_WINDOW: Duration = Duration::from_secs(10);

/// How long after the keys that copy a copy is theirs, in a linked window.
const COPY_WINDOW: Duration = Duration::from_secs(2);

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
    /// The session belongs to a linked window.
    is_guarded: bool,
    last_input: Option<Instant>,
    /// The person pressed the keys that copy or cut.
    last_copy: Option<Instant>,
    /// The person opened the desktop app (`desktop_open`).
    last_open: Option<Instant>,
    copies: Bucket,
    links: Bucket,
    opens: Bucket,
}

impl Intent {
    pub(super) fn new(is_guarded: bool) -> Self {
        Self {
            is_guarded,
            last_input: None,
            last_copy: None,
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

    /// The person pressed the keys that copy or cut.
    pub(super) fn copied(&mut self, now: Instant) {
        self.last_copy = Some(now);
    }

    /// The person opened the desktop app.
    pub(super) fn opened(&mut self, now: Instant) {
        self.last_open = Some(now);
    }

    /// Whether a link the daemon calls the person's counts as them opening the app. The daemon of
    /// a linked window can call any link that, whenever it likes: there it counts only while the
    /// person is in one of this program's windows (`is_in_front`).
    pub(super) fn trusts_link(&self, is_in_front: bool) -> bool {
        !self.is_guarded || is_in_front
    }

    /// `is_focused`: one of the session's windows has the focus.
    pub(super) fn allows_copy(&mut self, now: Instant, is_focused: bool) -> bool {
        let is_theirs = if self.is_guarded {
            within(self.last_copy, now, COPY_WINDOW)
        } else {
            within(self.last_input, now, INPUT_WINDOW)
        };
        is_focused && is_theirs && self.copies.take(now)
    }

    pub(super) fn allows_link(&mut self, now: Instant, is_focused: bool) -> bool {
        is_focused && within(self.last_input, now, INPUT_WINDOW) && self.links.take(now)
    }

    pub(super) fn allows_open(&mut self, now: Instant, is_focused: bool) -> bool {
        !self.is_guarded
            && is_focused
            && within(self.last_input, now, INPUT_WINDOW)
            && self.opens.take(now)
    }

    /// Whether a window may come forward with the focus rather than only ask for attention.
    pub(super) fn allows_focus(&self, now: Instant, is_focused: bool) -> bool {
        is_focused
            || within(self.last_input, now, FOCUS_WINDOW)
            || within(self.last_open, now, FOCUS_WINDOW)
    }
}

/// How a new window of the session comes up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Entrance {
    /// In front, with the focus.
    Forward,
    /// Behind, with a bounce in the Dock or a flash in the taskbar.
    Calling,
    /// Behind, and no more than that.
    Quiet,
}

impl Entrance {
    /// Whether the app must not come to the front as the window is made. macOS is asked for that
    /// each time a webview is made, whatever the window itself is told (`on_top::quiet`): in a
    /// linked window only one that comes forward may ask.
    pub(super) fn keeps_the_app_back(self, is_guarded: bool) -> bool {
        is_guarded && self != Self::Forward
    }
}

/// Whether doing what Linux asked of a window's frame can bring the window to the front.
pub(super) fn can_bring_forward(action: WindowAction) -> bool {
    match action {
        // Only with a button held down in the window.
        WindowAction::Move | WindowAction::Resize { .. } => false,
        // Windows shows a window again, and activates it, after each change of its state; macOS
        // goes to the space of one in full screen.
        WindowAction::Activate
        | WindowAction::Minimize
        | WindowAction::Maximize
        | WindowAction::Unmaximize
        | WindowAction::Fullscreen
        | WindowAction::Unfullscreen => true,
    }
}

/// What a new window's entrance goes by.
#[derive(Debug, Clone, Copy)]
pub(super) struct Arriving {
    /// It may take the focus ([`Intent::allows_focus`]).
    pub(super) focus: bool,
    /// It is the one the person waits for.
    pub(super) awaited: bool,
    /// The session belongs to a linked window.
    pub(super) is_guarded: bool,
}

impl Arriving {
    /// A first install takes minutes: if the person is still in this app (`is_in_front`), the
    /// window they asked for comes forward; from another app it only calls for them. A window
    /// only Linux asked for never comes forward this way. In a linked window nothing comes
    /// forward from another app, and only the window they wait for calls.
    pub(super) fn entrance(self, is_in_front: impl FnOnce() -> bool) -> Entrance {
        let is_wanted = self.focus || self.awaited;
        if self.focus && !self.is_guarded || is_wanted && is_in_front() {
            Entrance::Forward
        } else if self.awaited || !self.is_guarded {
            Entrance::Calling
        } else {
            Entrance::Quiet
        }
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
        let mut intent = Intent::new(false);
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
    async fn in_a_linked_window_only_the_keys_that_copy_let_a_copy_through() {
        let mut intent = Intent::new(true);
        intent.touch(Instant::now());
        assert!(!intent.allows_copy(Instant::now(), true), "any input");
        intent.copied(Instant::now());
        assert!(!intent.allows_copy(Instant::now(), false), "no focus");
        assert!(intent.allows_copy(Instant::now(), true));
        tokio::time::advance(COPY_WINDOW + Duration::from_millis(1)).await;
        intent.touch(Instant::now());
        assert!(!intent.allows_copy(Instant::now(), true), "too late");
        assert!(!intent.allows_open(Instant::now(), true), "never");
        assert!(intent.allows_link(Instant::now(), true));
    }

    #[test]
    fn believes_a_linked_windows_links_only_while_the_person_is_there() {
        assert!(Intent::new(false).trusts_link(false));
        assert!(Intent::new(false).trusts_link(true));
        assert!(!Intent::new(true).trusts_link(false));
        assert!(Intent::new(true).trusts_link(true));
    }

    #[test]
    fn a_linked_windows_new_windows_never_come_forward_from_another_app() {
        use Entrance::{Calling, Forward, Quiet};
        // May take the focus, waited for, the person is in this app: here, in a linked window.
        for (focus, awaited, is_in_front, own, linked) in [
            (true, true, true, Forward, Forward),
            (true, true, false, Forward, Calling),
            (true, false, true, Forward, Forward),
            (true, false, false, Forward, Quiet),
            (false, true, true, Forward, Forward),
            (false, true, false, Calling, Calling),
            (false, false, true, Calling, Quiet),
            (false, false, false, Calling, Quiet),
        ] {
            for (is_guarded, expected) in [(false, own), (true, linked)] {
                let arriving = Arriving {
                    focus,
                    awaited,
                    is_guarded,
                };
                assert_eq!(
                    arriving.entrance(|| is_in_front),
                    expected,
                    "{arriving:?} with the person here: {is_in_front}"
                );
            }
        }
    }

    #[test]
    fn only_a_window_that_comes_forward_may_take_a_linked_windows_app_along() {
        use Entrance::{Calling, Forward, Quiet};
        for (entrance, is_kept_back) in [(Forward, false), (Calling, true), (Quiet, true)] {
            assert_eq!(
                entrance.keeps_the_app_back(true),
                is_kept_back,
                "{entrance:?}"
            );
            assert!(!entrance.keeps_the_app_back(false), "{entrance:?}");
        }
    }

    #[test]
    fn every_change_of_a_windows_state_can_bring_it_forward_and_a_drag_cannot() {
        use WindowAction::{
            Activate, Fullscreen, Maximize, Minimize, Move, Resize, Unfullscreen, Unmaximize,
        };
        for action in [
            Activate,
            Minimize,
            Maximize,
            Unmaximize,
            Fullscreen,
            Unfullscreen,
        ] {
            assert!(can_bring_forward(action), "{action:?}");
        }
        let edge = cm_desktop_wire::Edge::BottomRight;
        for action in [Move, Resize { edge }] {
            assert!(!can_bring_forward(action), "{action:?}");
        }
    }

    #[tokio::test(start_paused = true)]
    async fn expires_ten_seconds_after_the_last_input() {
        let mut intent = Intent::new(false);
        intent.touch(Instant::now());
        tokio::time::advance(INPUT_WINDOW).await;
        assert!(intent.allows_copy(Instant::now(), true));
        tokio::time::advance(Duration::from_millis(1)).await;
        assert!(!intent.allows_copy(Instant::now(), true));
        assert!(!intent.allows_link(Instant::now(), true));
    }

    #[tokio::test(start_paused = true)]
    async fn allows_a_burst_then_one_per_interval() {
        let mut intent = Intent::new(false);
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
        let mut intent = Intent::new(false);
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
