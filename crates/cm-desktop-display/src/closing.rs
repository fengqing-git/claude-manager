//! Whether the app is over because its last window is gone, apart from processes and windows so
//! that it can be tested anywhere. An app without a window is memory nobody sees, so the session
//! ends it as quitting it does (`stopping`); never one that is about to show a window: the first
//! one of a session, one this computer asked for, or the one after a restart.

use std::time::{Duration, Instant};

/// How long the person's closing counts. Google Chrome may ask "Leave site?" first; once they
/// stayed, a restart much later is no close.
const CLOSE_COUNTS: Duration = Duration::from_secs(45);
/// A window on its way that is not there by then does not come.
const COMING_PATIENCE: Duration = Duration::from_secs(60);
/// From the person's closing to the end, for an app that keeps running without a window: long
/// enough to see a restart begin.
const CLOSE_SETTLE: Duration = Duration::from_millis(600);
/// No main process for this long: it quit, and is not between two of them.
const QUIT_SETTLE: Duration = Duration::from_millis(500);
/// The same while a window is on its way: what was to show it quit, as an app that is quitting
/// does with everything it is asked for.
const COMING_SETTLE: Duration = Duration::from_secs(1);

/// A main process: its pid, and when it started.
pub(crate) type Main = (i32, u64);

/// What the session sees of the app's processes at one look.
#[derive(Debug, Default)]
pub(crate) struct Seen {
    pub mains: Vec<Main>,
    /// Something that starts the app again waits or runs.
    pub is_restarting: bool,
    /// Claude Code under this app is answering: ending it would cut the answer off.
    pub is_answering: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// A window is there, or none was ever shown: nothing to look for.
    Settled,
    LookAgain,
    /// It quit by itself.
    HasQuit,
    /// It runs on without a window: it is to be asked to quit.
    Windowless,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    /// The session has shown no window yet.
    Starting,
    Shown,
    /// None is there; one is on its way since then.
    Coming(Instant),
    /// The last one is gone since then.
    Gone(Instant),
}

#[derive(Debug)]
pub(crate) struct Closing {
    /// How long the app may run without a window the person did not close.
    grace: Duration,
    /// Whether the app ends itself with its last window, given `grace` to do so.
    quits_itself: bool,
    phase: Phase,
    /// The person last closed a window.
    closed_at: Option<Instant>,
    /// The last window went because of it.
    is_closed: bool,
    /// The main processes as the last window went.
    mains: Vec<Main>,
    without_main_since: Option<Instant>,
}

impl Closing {
    pub fn new(grace: Duration, quits_itself: bool) -> Self {
        Self {
            grace,
            quits_itself,
            phase: Phase::Starting,
            closed_at: None,
            is_closed: false,
            mains: Vec::new(),
            without_main_since: None,
        }
    }

    /// The person closed a window; the app may still ask them whether to.
    pub fn close_asked(&mut self, now: Instant) {
        self.closed_at = Some(now);
    }

    /// This computer asks the app for a window.
    pub fn window_asked(&mut self, now: Instant) {
        if matches!(self.phase, Phase::Coming(_) | Phase::Gone(_)) {
            self.coming(now);
        }
    }

    pub fn window_shown(&mut self) {
        self.phase = Phase::Shown;
        self.without_main_since = None;
    }

    /// The last window went away while `mains` ran; false when there was none.
    pub fn windows_gone(&mut self, mains: Vec<Main>, now: Instant) -> bool {
        if self.phase != Phase::Shown {
            return false;
        }
        self.phase = Phase::Gone(now);
        self.is_closed = self
            .closed_at
            .take()
            .is_some_and(|at| now.saturating_duration_since(at) <= CLOSE_COUNTS);
        self.mains = mains;
        true
    }

    /// Looked at again and again once the last window is gone.
    pub fn look(&mut self, seen: &Seen, now: Instant) -> Verdict {
        let since = match self.phase {
            Phase::Starting | Phase::Shown => return Verdict::Settled,
            Phase::Coming(since) => {
                if self.has_quit(seen, COMING_SETTLE, now) {
                    return Verdict::HasQuit;
                }
                if now.saturating_duration_since(since) >= COMING_PATIENCE {
                    self.gone_again(seen, now);
                }
                return Verdict::LookAgain;
            }
            Phase::Gone(since) => since,
        };
        let is_new = |main: &Main| !self.mains.contains(main);
        if seen.is_restarting || seen.mains.iter().any(is_new) {
            self.coming(now);
            return Verdict::LookAgain;
        }
        if self.has_quit(seen, QUIT_SETTLE, now) {
            return Verdict::HasQuit;
        }
        if seen.mains.is_empty() {
            return Verdict::LookAgain;
        }
        if seen.is_answering {
            self.gone_again(seen, now);
            return Verdict::LookAgain;
        }
        let patience = if self.is_closed && !self.quits_itself {
            CLOSE_SETTLE
        } else {
            self.grace
        };
        if now.saturating_duration_since(since) >= patience {
            Verdict::Windowless
        } else {
            Verdict::LookAgain
        }
    }

    fn coming(&mut self, now: Instant) {
        self.phase = Phase::Coming(now);
        self.without_main_since = None;
    }

    /// Whether nothing of the app has run for `settle`.
    fn has_quit(&mut self, seen: &Seen, settle: Duration, now: Instant) -> bool {
        if seen.is_restarting || !seen.mains.is_empty() {
            self.without_main_since = None;
            return false;
        }
        let since = *self.without_main_since.get_or_insert(now);
        now.saturating_duration_since(since) >= settle
    }

    /// Still no window, for a reason that is over: the whole grace runs again.
    fn gone_again(&mut self, seen: &Seen, now: Instant) {
        self.phase = Phase::Gone(now);
        self.is_closed = false;
        self.mains.clone_from(&seen.mains);
        self.without_main_since = None;
    }
}

#[cfg(test)]
#[path = "closing_tests.rs"]
mod tests;
