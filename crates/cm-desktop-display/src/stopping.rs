//! The order a session stops its app in once it ends (`linux::session`), apart from processes
//! and windows so that it can be tested anywhere:
//!
//! 1. Google Chrome is asked to quit as its Exit menu item quits it (SIGINT to its main
//!    process), and gets [`QUIT_GRACE`] to do so: it closes its windows, keeps them for the
//!    next start and writes its cookies.
//! 2. An app that ends its helpers itself has its main process alone stopped (SIGTERM). It gets
//!    [`STOP_GRACE`] but for the last [`REST_GRACE`] of it.
//! 3. Everything else the session started gets SIGTERM, then SIGKILL [`STOP_GRACE`] after step 2
//!    began: work under an app that hangs, such as Claude Code's, has a moment to save itself.
//!
//! The session serves the app's connections all the while.

use std::time::{Duration, Instant};

use crate::app_spec::AppSpec;

/// A normal quit takes Google Chrome a second or two.
pub(crate) const QUIT_GRACE: Duration = Duration::from_secs(5);
pub(crate) const STOP_GRACE: Duration = Duration::from_secs(5);
/// What is left of [`STOP_GRACE`] for the rest, however long the main process takes.
const REST_GRACE: Duration = Duration::from_secs(1);
/// Once the app quit by itself, only what it left behind is stopped.
const EXITED_GRACE: Duration = Duration::from_secs(1);

/// What the main process is asked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ask {
    /// SIGINT: Google Chrome quits as its Exit menu item quits it.
    Quit,
    /// SIGTERM: Google Chrome takes it for the session ending and saves less.
    Stop,
}

/// The app as its session ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AppState {
    /// With a window or without one.
    Running,
    /// Its main process quit by itself.
    Exited,
}

/// The session as stopping needs it.
pub(crate) trait Stopping {
    fn now(&self) -> Instant;
    /// Whether one of the app's main processes still runs.
    fn is_main_running(&mut self) -> bool;
    fn ask_main(&mut self, ask: Ask);
    /// SIGTERM to everything the session started; whether anything was left.
    fn terminate_rest(&mut self) -> bool;
    fn has_rest(&mut self) -> bool;
    fn kill_rest(&mut self);
    /// Serves the app's connections for a moment.
    fn serve(&mut self);
}

/// Stops `spec`'s app.
pub(crate) fn stop(session: &mut impl Stopping, spec: &AppSpec, app: AppState) {
    if spec.asks_to_quit_first && app != AppState::Exited && session.is_main_running() {
        session.ask_main(Ask::Quit);
        let deadline = session.now() + QUIT_GRACE;
        wait(session, deadline, |session| session.is_main_running());
    }
    let (grace, kept_for_rest) = if app == AppState::Exited {
        (EXITED_GRACE, Duration::ZERO)
    } else {
        (STOP_GRACE, REST_GRACE)
    };
    let deadline = session.now() + grace;
    if spec.stops_main_first && session.is_main_running() {
        session.ask_main(Ask::Stop);
        let its_deadline = deadline - kept_for_rest;
        wait(session, its_deadline, |session| session.is_main_running());
    }
    if session.terminate_rest() {
        wait(session, deadline, |session| session.has_rest());
    }
    session.kill_rest();
}

fn wait<S: Stopping>(session: &mut S, deadline: Instant, is_busy: impl Fn(&mut S) -> bool) {
    while is_busy(session) && session.now() < deadline {
        session.serve();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app_spec::AppKind;

    const STEP: Duration = Duration::from_millis(50);

    /// An app whose main process ends some time after it is asked one thing or another,
    /// or never; the clock moves only while the session serves.
    struct Session {
        started: Instant,
        now: Instant,
        ends_after_quit: Option<Duration>,
        ends_after_stop: Option<Duration>,
        main_ends_at: Option<Instant>,
        is_main_running: bool,
        rest_ends_after: Option<Duration>,
        rest_ends_at: Option<Instant>,
        has_rest: bool,
        /// The rest had not ended by itself when it was killed.
        has_rest_at_kill: bool,
        done: Vec<(Duration, String)>,
    }

    impl Session {
        fn new(ends_after_quit: Option<Duration>, ends_after_stop: Option<Duration>) -> Self {
            let now = Instant::now();
            Self {
                started: now,
                now,
                ends_after_quit,
                ends_after_stop,
                main_ends_at: None,
                is_main_running: true,
                rest_ends_after: Some(Duration::from_millis(200)),
                rest_ends_at: None,
                has_rest: true,
                has_rest_at_kill: false,
                done: Vec::new(),
            }
        }

        fn note(&mut self, what: &str) {
            self.done.push((self.now - self.started, what.to_owned()));
        }

        fn steps(&self) -> Vec<&str> {
            self.done.iter().map(|(_, what)| what.as_str()).collect()
        }

        fn at(&self, what: &str) -> Duration {
            self.done
                .iter()
                .find(|(_, done)| done == what)
                .map(|(at, _)| *at)
                .unwrap_or_else(|| panic!("no {what}: {:?}", self.done))
        }
    }

    impl Stopping for Session {
        fn now(&self) -> Instant {
            self.now
        }

        fn is_main_running(&mut self) -> bool {
            self.is_main_running
        }

        fn ask_main(&mut self, ask: Ask) {
            self.note(&format!("{ask:?}"));
            let after = match ask {
                Ask::Quit => self.ends_after_quit,
                Ask::Stop => self.ends_after_stop,
            };
            if let Some(after) = after {
                let at = self.now + after;
                self.main_ends_at = Some(self.main_ends_at.map_or(at, |earlier| earlier.min(at)));
            }
        }

        fn terminate_rest(&mut self) -> bool {
            self.note("terminate");
            if let Some(after) = self.rest_ends_after {
                self.rest_ends_at = Some(self.now + after);
            }
            self.has_rest
        }

        fn has_rest(&mut self) -> bool {
            self.has_rest
        }

        fn kill_rest(&mut self) {
            self.note("kill");
            self.has_rest_at_kill = self.has_rest;
            self.has_rest = false;
            self.is_main_running = false;
        }

        fn serve(&mut self) {
            self.now += STEP;
            if self.main_ends_at.is_some_and(|at| self.now >= at) {
                self.is_main_running = false;
            }
            if self.rest_ends_at.is_some_and(|at| self.now >= at) {
                self.has_rest = false;
            }
        }
    }

    #[test]
    fn google_chrome_quits_as_its_menu_does_before_anything_is_signalled() {
        let mut session = Session::new(Some(Duration::from_millis(1500)), None);
        stop(&mut session, AppKind::Chrome.spec(), AppState::Running);
        assert_eq!(session.steps(), ["Quit", "terminate", "kill"]);
        assert!(session.at("terminate") < Duration::from_secs(2));
    }

    #[test]
    fn a_google_chrome_that_does_not_quit_in_time_is_stopped_as_before() {
        let mut session = Session::new(None, Some(Duration::from_millis(500)));
        stop(&mut session, AppKind::Chrome.spec(), AppState::Running);
        assert_eq!(session.steps(), ["Quit", "Stop", "terminate", "kill"]);
        let stopped = session.at("Stop");
        assert!(
            (QUIT_GRACE..QUIT_GRACE + STEP * 2).contains(&stopped),
            "{stopped:?}"
        );
    }

    #[test]
    fn an_app_that_ignores_everything_is_killed_within_both_graces() {
        let mut session = Session::new(None, None);
        session.rest_ends_after = None;
        stop(&mut session, AppKind::Chrome.spec(), AppState::Running);
        assert_eq!(session.steps(), ["Quit", "Stop", "terminate", "kill"]);
        let killed = session.at("kill");
        let limit = QUIT_GRACE + STOP_GRACE + STEP * 2;
        assert!(killed < limit, "{killed:?}");
        assert!(killed >= QUIT_GRACE + STOP_GRACE, "{killed:?}");
    }

    #[test]
    fn claude_desktop_is_left_its_helpers_while_it_quits() {
        let quits = Duration::from_millis(1500);
        let mut session = Session::new(None, Some(quits));
        stop(&mut session, AppKind::Claude.spec(), AppState::Running);
        assert_eq!(session.steps(), ["Stop", "terminate", "kill"]);
        assert!(session.at("terminate") >= quits);
        assert!(session.at("kill") < Duration::from_secs(2));
        assert!(!session.has_rest_at_kill);
    }

    #[test]
    fn what_an_app_that_hangs_was_running_still_gets_a_moment_to_end() {
        for kind in [AppKind::Claude, AppKind::Chrome] {
            let mut session = Session::new(None, None);
            session.rest_ends_after = Some(Duration::from_millis(800));
            stop(&mut session, kind.spec(), AppState::Running);
            let asked = session.at("Stop");
            let told = session.at("terminate") - asked;
            let left_it = STOP_GRACE - REST_GRACE;
            assert!(
                (left_it..left_it + STEP * 2).contains(&told),
                "{kind:?} {told:?}"
            );
            assert!(!session.has_rest_at_kill, "{kind:?}");
            assert!(session.at("kill") - asked < STOP_GRACE, "{kind:?}");
        }
    }

    #[test]
    fn a_claude_desktop_that_does_not_quit_is_killed_within_one_grace() {
        let mut session = Session::new(None, None);
        session.rest_ends_after = None;
        stop(&mut session, AppKind::Claude.spec(), AppState::Running);
        assert_eq!(session.steps(), ["Stop", "terminate", "kill"]);
        let killed = session.at("kill");
        assert!(
            (STOP_GRACE..STOP_GRACE + STEP * 2).contains(&killed),
            "{killed:?}"
        );
    }

    #[test]
    fn an_app_that_quit_by_itself_only_has_what_it_left_stopped() {
        let mut session = Session::new(None, None);
        session.is_main_running = false;
        session.rest_ends_after = None;
        stop(&mut session, AppKind::Chrome.spec(), AppState::Exited);
        assert_eq!(session.steps(), ["terminate", "kill"]);
        let killed = session.at("kill");
        assert!(
            (EXITED_GRACE..EXITED_GRACE + STEP * 2).contains(&killed),
            "{killed:?}"
        );
    }

    #[test]
    fn a_main_process_left_after_the_app_counted_as_gone_is_stopped_not_asked_to_quit() {
        let mut session = Session::new(Some(Duration::ZERO), Some(Duration::ZERO));
        stop(&mut session, AppKind::Chrome.spec(), AppState::Exited);
        assert_eq!(session.steps(), ["Stop", "terminate", "kill"]);
    }
}
