//! Whether the Dock shows Claude Manager. With the preference on, the app leaves it only while
//! nothing of it is on screen but the menu bar extra, which is then the way back. The quit
//! setting plays no part: closing the window never quits, and quitting takes the icon along.

use std::time::{Duration, Instant};

/// Leaving the Dock right after coming back can leave a second icon in it (the macOS bug
/// tao's `DOCK_SHOW_TIMEOUT` works around), so the icon stays at least this long. A window
/// leaving full screen, which animates, gets as long.
pub(crate) const SETTLE: Duration = Duration::from_secs(1);

/// What the decision looks at, read on the main thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Scene {
    /// 「在背景執行時隱藏 Dock 圖示」; off until the daemon's first snapshot says otherwise.
    pub(crate) hides_in_background: bool,
    /// The main window is on screen, or the person has not closed it: minimized into the
    /// Dock, hidden with the app (⌘H), or the app still starting.
    pub(crate) is_main_window_open: bool,
    /// Another window of the app is up: a desktop window while there is no helper app to
    /// hold it.
    pub(crate) has_other_windows: bool,
    /// The menu bar extra is in the menu bar.
    pub(crate) has_menu_bar_extra: bool,
}

pub(crate) fn shows_icon(scene: Scene) -> bool {
    !scene.hides_in_background
        || scene.is_main_window_open
        || scene.has_other_windows
        || !scene.has_menu_bar_extra
}

/// Whether a launch stays in the background, with neither the window nor a Dock icon: only a
/// launch by the login item, with the preference on and the menu bar extra there to come back
/// by. Unknown preferences (no daemon yet) read as off, so the window shows as before.
pub(crate) fn starts_in_background(
    is_login_launch: bool,
    hides_in_background: bool,
    has_menu_bar_extra: bool,
) -> bool {
    is_login_launch && hides_in_background && has_menu_bar_extra
}

/// How much longer the icon stays at `now`, when it may not leave before `held_until`.
pub(crate) fn wait_before_hiding(now: Instant, held_until: Instant) -> Option<Duration> {
    held_until
        .checked_duration_since(now)
        .filter(|wait| !wait.is_zero())
}

/// The later of two holds: neither a settle nor a full-screen wait cuts the other short.
pub(crate) fn hold(held_until: Instant, now: Instant) -> Instant {
    held_until.max(now + SETTLE)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The main window closed, the menu bar extra up, and the preference on.
    const IN_BACKGROUND: Scene = Scene {
        hides_in_background: true,
        is_main_window_open: false,
        has_other_windows: false,
        has_menu_bar_extra: true,
    };

    #[test]
    fn leaves_the_dock_only_in_the_background_with_the_preference_on() {
        assert!(!shows_icon(IN_BACKGROUND));
        let without_preference = Scene {
            hides_in_background: false,
            ..IN_BACKGROUND
        };
        assert!(
            shows_icon(without_preference),
            "today's behaviour by default"
        );
    }

    #[test]
    fn stays_in_the_dock_while_the_main_window_is_open() {
        let open = Scene {
            is_main_window_open: true,
            ..IN_BACKGROUND
        };
        assert!(
            shows_icon(open),
            "⌘Tab, the menus and editing shortcuts need it"
        );
    }

    #[test]
    fn stays_in_the_dock_while_another_window_of_the_app_is_up() {
        let other = Scene {
            has_other_windows: true,
            ..IN_BACKGROUND
        };
        assert!(shows_icon(other));
    }

    #[test]
    fn never_leaves_the_app_without_a_way_back() {
        let without_extra = Scene {
            has_menu_bar_extra: false,
            ..IN_BACKGROUND
        };
        assert!(shows_icon(without_extra));
    }

    #[test]
    fn only_a_login_launch_with_the_preference_and_the_extra_starts_in_the_background() {
        assert!(starts_in_background(true, true, true));
        assert!(
            !starts_in_background(false, true, true),
            "opened from Finder, Spotlight or the Dock: the window shows"
        );
        assert!(
            !starts_in_background(true, false, true),
            "today's behaviour"
        );
        assert!(
            !starts_in_background(true, true, false),
            "no menu bar extra to come back by"
        );
    }

    #[test]
    fn waits_out_the_hold_and_no_longer() {
        let shown = Instant::now();
        let held_until = hold(shown, shown);
        assert_eq!(wait_before_hiding(shown, held_until), Some(SETTLE));
        let later = shown + Duration::from_millis(300);
        assert_eq!(
            wait_before_hiding(later, held_until),
            Some(Duration::from_millis(700))
        );
        assert_eq!(wait_before_hiding(shown + SETTLE, held_until), None);
        assert_eq!(wait_before_hiding(shown + 90 * SETTLE, held_until), None);
    }

    #[test]
    fn a_new_hold_never_shortens_an_earlier_one() {
        let shown = Instant::now();
        let held_until = hold(shown, shown + Duration::from_millis(500));
        assert_eq!(held_until, shown + Duration::from_millis(1500));
        assert_eq!(hold(held_until, shown), held_until, "kept");
    }

    #[test]
    fn hides_in_no_other_scene() {
        for bits in 0..16_u8 {
            let scene = Scene {
                hides_in_background: bits & 1 != 0,
                is_main_window_open: bits & 2 != 0,
                has_other_windows: bits & 4 != 0,
                has_menu_bar_extra: bits & 8 != 0,
            };
            assert_eq!(shows_icon(scene), scene != IN_BACKGROUND, "{scene:?}");
        }
    }
}
