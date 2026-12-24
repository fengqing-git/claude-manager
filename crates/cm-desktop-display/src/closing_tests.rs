use super::*;
use crate::app_spec::AppKind;

const OLD: Main = (10, 100);
const NEW: Main = (20, 200);
const LOOK: Duration = LOOK_EVERY;
/// The app's main window, and another it has or shows later.
const MAIN: WindowId = 1;
const OTHER: WindowId = 2;

/// An app whose clock moves from look to look.
struct App {
    closing: Closing,
    now: Instant,
    seen: Seen,
}

impl App {
    /// With a window, `MAIN`, running as `OLD`.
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
        self.closing.close_asked(MAIN, self.now);
    }

    fn windows_gone(&mut self) {
        self.last_gone(MAIN);
    }

    /// `window` goes, and none is left.
    fn last_gone(&mut self, window: WindowId) {
        let mains = self.seen.mains.clone();
        assert!(self.closing.windows_gone(Some(window), mains, self.now));
    }

    fn look(&mut self) -> Verdict {
        self.closing.look(&self.seen, self.now)
    }

    /// Looks as often as it is told to, for up to `limit`: when it was over, and how.
    fn over_within(&mut self, limit: Duration) -> Option<(Duration, Verdict)> {
        let began = self.now;
        let mut next = LOOK_EVERY;
        while self.now - began < limit {
            self.now += next;
            match self.look() {
                Verdict::LookAgain(after) => next = after,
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
        assert_eq!(app.look(), Verdict::Settled);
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
    app.last_gone(OTHER);
    let (after, _) = app.over_within(seconds(30)).unwrap();
    assert!(after >= seconds(10), "{after:?}");
}

#[test]
fn a_small_window_the_person_closed_says_nothing_about_the_main_one() {
    let mut app = App::shown(AppKind::Claude);
    app.closing.close_asked(OTHER, app.now);
    app.closing.window_shown();
    // Half a minute later the app replaces its main window by itself.
    app.after(seconds(30));
    app.windows_gone();
    assert_eq!(app.over_within(seconds(1)), None, "another is on its way");
    app.closing.window_shown();
    assert_eq!(app.look(), Verdict::Settled);

    app.last_gone(OTHER + 1);
    let (after, _) = app.over_within(seconds(30)).unwrap();
    assert!(after >= seconds(10), "{after:?}");
}

#[test]
fn windows_the_person_closed_may_go_in_any_order() {
    for goes_last in [MAIN, OTHER] {
        let mut app = App::shown(AppKind::Claude);
        for window in [MAIN, OTHER] {
            app.closing.close_asked(window, app.now);
            app.after(seconds(2));
        }
        app.last_gone(goes_last);
        let (after, how) = app.over_within(seconds(30)).unwrap();
        assert_eq!(how, Verdict::Windowless);
        assert!(after <= seconds(1), "{after:?}");
    }
}

#[test]
fn a_click_on_the_button_that_closes_ends_the_app_with_its_window() {
    let mut app = App::shown(AppKind::Claude);
    app.closing.close_clicked(MAIN, app.now);
    app.after(seconds(1));
    app.windows_gone();
    let (after, how) = app.over_within(seconds(30)).unwrap();
    assert_eq!(how, Verdict::Windowless);
    assert!((seconds(2)..seconds(3)).contains(&after), "{after:?}");
}

#[test]
fn a_click_counts_for_its_own_window_and_not_for_long() {
    let mut another_goes = App::shown(AppKind::Claude);
    another_goes.closing.close_clicked(OTHER, another_goes.now);
    another_goes.windows_gone();

    let mut goes_later = App::shown(AppKind::Claude);
    goes_later.closing.close_clicked(MAIN, goes_later.now);
    goes_later.after(CLICK_COUNTS + LOOK);
    goes_later.windows_gone();

    for mut app in [another_goes, goes_later] {
        let (after, how) = app.over_within(seconds(30)).unwrap();
        assert_eq!(how, Verdict::Windowless);
        assert!(after >= seconds(10), "{after:?}");
    }
}

#[test]
fn an_app_that_replaces_the_window_the_person_clicked_is_not_ended() {
    let mut app = App::shown(AppKind::Claude);
    app.closing.close_clicked(MAIN, app.now);
    app.windows_gone();
    assert_eq!(app.over_within(Duration::from_millis(1500)), None);
    app.closing.window_shown();
    assert_eq!(app.look(), Verdict::Settled);

    // Nor one that starts again.
    let mut app = App::shown(AppKind::Claude);
    app.closing.close_clicked(MAIN, app.now);
    app.windows_gone();
    assert_eq!(app.over_within(seconds(1)), None);
    app.seen = running(&[NEW]);
    assert_eq!(app.over_within(seconds(20)), None);
}

#[test]
fn a_close_this_computer_asked_for_counts_before_a_click() {
    let mut app = App::shown(AppKind::Claude);
    app.closing.close_clicked(MAIN, app.now);
    app.close_asked();
    app.closing.close_clicked(MAIN, app.now);
    app.windows_gone();
    let (after, _) = app.over_within(seconds(30)).unwrap();
    assert!(after <= seconds(1), "{after:?}");
}

#[test]
fn an_app_that_has_shown_no_window_is_left_alone() {
    let mut closing = Closing::new(seconds(10), true);
    let now = Instant::now();
    closing.close_asked(MAIN, now);
    closing.window_asked(now);
    assert!(!closing.windows_gone(Some(MAIN), vec![OLD], now));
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

#[test]
fn an_app_that_answers_without_a_window_is_looked_at_less_often() {
    let often = Verdict::LookAgain(LOOK_EVERY);
    let mut app = App::shown(AppKind::Claude);
    app.windows_gone();
    assert_eq!(app.look(), often);
    app.seen.is_answering = true;
    for _ in 0..3 {
        let Verdict::LookAgain(after) = app.look() else {
            panic!("it is not over");
        };
        assert!((seconds(1)..=seconds(2)).contains(&after), "{after:?}");
        app.after(after);
    }

    app.seen.is_answering = false;
    assert_eq!(app.look(), often, "the answer is over");
    app.seen.is_answering = true;
    app.closing.window_shown();
    assert_eq!(app.look(), Verdict::Settled);
    app.windows_gone();
    app.seen = running(&[NEW]);
    assert_eq!(app.look(), often, "one that starts again");
}
