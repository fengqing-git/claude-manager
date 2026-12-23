use super::*;
use crate::app_spec::AppKind;

const OLD: Main = (10, 100);
const NEW: Main = (20, 200);
const LOOK: Duration = Duration::from_millis(250);

/// An app whose clock moves from look to look.
struct App {
    closing: Closing,
    now: Instant,
    seen: Seen,
}

impl App {
    /// With a window, running as `OLD`.
    fn shown(kind: AppKind) -> Self {
        let spec = kind.spec();
        let mut closing = Closing::new(spec.windowless_grace, spec.quits_with_last_window);
        closing.window_shown();
        Self {
            closing,
            now: Instant::now(),
            seen: running(&[OLD]),
        }
    }

    fn after(&mut self, wait: Duration) {
        self.now += wait;
    }

    fn close_asked(&mut self) {
        self.closing.close_asked(self.now);
    }

    fn windows_gone(&mut self) {
        let mains = self.seen.mains.clone();
        assert!(self.closing.windows_gone(mains, self.now));
    }

    /// Looks for up to `limit`: when it was over, and how.
    fn over_within(&mut self, limit: Duration) -> Option<(Duration, Verdict)> {
        let began = self.now;
        while self.now - began < limit {
            self.now += LOOK;
            match self.closing.look(&self.seen, self.now) {
                Verdict::LookAgain => {}
                Verdict::Settled => return None,
                over => return Some((self.now - began, over)),
            }
        }
        None
    }
}

fn running(mains: &[Main]) -> Seen {
    Seen {
        mains: mains.to_vec(),
        ..Seen::default()
    }
}

fn seconds(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

#[test]
fn an_app_whose_last_window_the_person_closed_is_over_at_once() {
    let mut app = App::shown(AppKind::Claude);
    app.close_asked();
    app.after(LOOK);
    app.windows_gone();
    let (after, how) = app.over_within(seconds(30)).unwrap();
    assert_eq!(how, Verdict::Windowless);
    assert!(after <= seconds(1), "{after:?}");
}

#[test]
fn an_app_that_closed_its_window_itself_gets_a_while_to_show_another() {
    for kind in [AppKind::Claude, AppKind::Chrome] {
        let mut app = App::shown(kind);
        app.windows_gone();
        let (after, how) = app.over_within(seconds(30)).unwrap();
        assert_eq!(how, Verdict::Windowless);
        assert!(
            (seconds(10)..seconds(11)).contains(&after),
            "{kind:?} {after:?}"
        );
    }
}

#[test]
fn an_app_that_quit_with_its_window_is_over_soon_and_not_asked_to_quit() {
    let mut app = App::shown(AppKind::Chrome);
    app.close_asked();
    app.windows_gone();
    assert_eq!(app.over_within(seconds(1)), None, "it still quits");
    app.seen = running(&[]);
    let (after, how) = app.over_within(seconds(30)).unwrap();
    assert_eq!(how, Verdict::HasQuit);
    assert!(after <= seconds(1), "{after:?}");
}

#[test]
fn google_chrome_is_not_asked_to_quit_while_it_quits_by_itself() {
    let mut app = App::shown(AppKind::Chrome);
    app.close_asked();
    app.windows_gone();
    let (after, how) = app.over_within(seconds(30)).unwrap();
    assert_eq!(how, Verdict::Windowless);
    assert!(after >= seconds(10), "{after:?}");
}

#[test]
fn a_restart_of_google_chrome_is_not_cut_off() {
    // Also right after the person closed a window and stayed.
    for asked in [false, true] {
        let mut app = App::shown(AppKind::Chrome);
        if asked {
            app.close_asked();
            app.after(seconds(5));
        }
        app.windows_gone();
        assert_eq!(app.over_within(seconds(7)), None, "the old one ends slowly");
        // The script that starts the new one, then the new one itself.
        app.seen = Seen {
            is_restarting: true,
            ..Seen::default()
        };
        assert_eq!(app.over_within(LOOK), None);
        app.seen = running(&[NEW]);
        assert_eq!(app.over_within(seconds(20)), None);
        app.closing.window_shown();
        assert_eq!(app.closing.look(&app.seen, app.now), Verdict::Settled);
    }
}

#[test]
fn a_restart_of_claude_desktop_is_not_cut_off() {
    for asked in [false, true] {
        let mut app = App::shown(AppKind::Claude);
        if asked {
            app.close_asked();
        }
        // The relauncher waits before the windows go.
        app.seen.is_restarting = true;
        app.windows_gone();
        assert_eq!(app.over_within(seconds(8)), None);
        app.seen = running(&[NEW]);
        assert_eq!(app.over_within(seconds(20)), None);
    }
}

#[test]
fn a_gap_between_two_main_processes_is_no_quit() {
    let mut app = App::shown(AppKind::Claude);
    app.windows_gone();
    app.seen = running(&[]);
    assert_eq!(app.over_within(LOOK), None);
    app.seen = running(&[NEW]);
    assert_eq!(app.over_within(seconds(20)), None);
}

#[test]
fn a_close_the_person_took_back_does_not_count_for_long() {
    let mut app = App::shown(AppKind::Claude);
    app.close_asked();
    app.after(CLOSE_COUNTS + seconds(1));
    app.windows_gone();
    let (after, _) = app.over_within(seconds(30)).unwrap();
    assert!(after >= seconds(10), "{after:?}");
}

#[test]
fn a_close_counts_for_one_window_going_only() {
    let mut app = App::shown(AppKind::Claude);
    app.close_asked();
    app.windows_gone();
    app.closing.window_asked(app.now);
    app.closing.window_shown();
    app.windows_gone();
    let (after, _) = app.over_within(seconds(30)).unwrap();
    assert!(after >= seconds(10), "{after:?}");
}

#[test]
fn an_app_that_has_shown_no_window_is_left_alone() {
    let mut closing = Closing::new(seconds(10), true);
    let now = Instant::now();
    closing.close_asked(now);
    closing.window_asked(now);
    assert!(!closing.windows_gone(vec![OLD], now));
    let later = now + seconds(600);
    assert_eq!(closing.look(&running(&[OLD]), later), Verdict::Settled);
}

#[test]
fn an_app_asked_for_a_window_is_left_time_to_show_it() {
    let mut app = App::shown(AppKind::Claude);
    app.close_asked();
    app.windows_gone();
    app.after(LOOK);
    app.closing.window_asked(app.now);
    assert_eq!(app.over_within(seconds(50)), None);
    // One that never comes: over after all.
    let (_, how) = app.over_within(seconds(60)).unwrap();
    assert_eq!(how, Verdict::Windowless);
}

#[test]
fn an_app_that_quits_as_it_is_asked_for_a_window_is_over_soon() {
    let mut app = App::shown(AppKind::Claude);
    app.close_asked();
    app.windows_gone();
    app.after(LOOK);
    app.closing.window_asked(app.now);
    assert_eq!(app.over_within(seconds(3)), None, "it still quits");
    app.seen = running(&[]);
    assert_eq!(app.over_within(LOOK * 3), None, "one may start just now");
    let (after, how) = app.over_within(seconds(30)).unwrap();
    assert_eq!(how, Verdict::HasQuit);
    assert!(after <= seconds(1), "{after:?}");
}

#[test]
fn an_answer_is_not_cut_off() {
    let mut app = App::shown(AppKind::Claude);
    app.close_asked();
    app.seen.is_answering = true;
    app.windows_gone();
    assert_eq!(app.over_within(seconds(3600)), None);
    // Nor is the next one, a moment later.
    app.seen.is_answering = false;
    assert_eq!(app.over_within(seconds(5)), None);
    app.seen.is_answering = true;
    assert_eq!(app.over_within(seconds(60)), None);
    app.seen.is_answering = false;
    let (after, how) = app.over_within(seconds(30)).unwrap();
    assert_eq!(how, Verdict::Windowless);
    assert!(after <= seconds(11), "{after:?}");
}
