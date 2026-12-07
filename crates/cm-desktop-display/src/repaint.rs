//! After a live light/dark switch Chromium repaints everything but the pixels outside Claude's
//! rounded top corners, which keep the old colours; the Mac's title strip repeats the top row,
//! so they show as two tall bars. Only a resize makes it paint the whole window again. So once a
//! toplevel has repainted after a switch, it is configured a pixel shorter and back, and this
//! computer never sees the shorter size: no `window` message and no frame until the app draws
//! its own size again, and that frame is whole.
//!
//! A new scale can need the same resize: see `Watch::rescale`.

use std::time::{Duration, Instant};

/// From the first large repaint, how long the app may go on changing colours.
const SETTLE: Duration = Duration::from_secs(1);
/// With no large repaint seen, the hidden resize comes anyway this long after the switch.
const REPAINT_LIMIT: Duration = Duration::from_secs(8);
/// A toplevel kept busy (a popup open) this long after a light/dark switch is left as it is.
const WATCH_LIMIT: Duration = Duration::from_secs(30);
/// How long the app has to draw the shorter size, and then its own size again.
const SHORTER_LIMIT: Duration = Duration::from_secs(1);
const RESTORE_LIMIT: Duration = Duration::from_secs(2);
/// Hidden resizes per switch, when this computer's configures keep overtaking the shorter one.
pub(crate) const MAX_ATTEMPTS: u8 = 3;
/// How long a toplevel told a new scale has to draw at it before its hidden resize.
const RESCALE_SETTLE: Duration = Duration::from_secs(1);

/// Why a toplevel gets a hidden resize.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    /// A light/dark switch.
    Appearance,
    /// A new scale (see `Watch::rescale`).
    Scale,
}

impl Cause {
    /// The prefix of its trace lines.
    pub fn label(self) -> &'static str {
        match self {
            Self::Appearance => "appearance",
            Self::Scale => "scale",
        }
    }
}

/// A toplevel between a switch and its hidden resize.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Watch {
    since: Instant,
    due: Instant,
    has_repainted: bool,
    is_postponed: bool,
    pub attempt: u8,
    pub cause: Cause,
}

impl Watch {
    pub fn new(now: Instant) -> Self {
        Self {
            since: now,
            due: now + REPAINT_LIMIT,
            has_repainted: false,
            is_postponed: false,
            attempt: 0,
            cause: Cause::Appearance,
        }
    }

    /// Another hidden resize, at once.
    pub fn again(now: Instant, attempt: u8, cause: Cause) -> Self {
        Self {
            due: now,
            has_repainted: true,
            attempt,
            cause,
            ..Self::new(now)
        }
    }

    /// The scale changed. Chromium's software renderer before 160 keeps the old scale when the
    /// window's pixels stay the same size (a maximized window): it draws the new logical size
    /// at the old scale until its pixel size changes. So a toplevel still drawing at another
    /// scale a moment later gets the hidden resize.
    pub fn rescale(now: Instant) -> Self {
        Self {
            due: now + RESCALE_SETTLE,
            has_repainted: true,
            cause: Cause::Scale,
            ..Self::new(now)
        }
    }

    /// A commit of the same size changing `changed` of the window's `area` (buffer pixels):
    /// the first one over a quarter is taken for the app's repaint in the new colours.
    /// Returns whether it was.
    pub fn commit(&mut self, changed: i64, area: i64, now: Instant) -> bool {
        if self.has_repainted || area <= 0 || changed.saturating_mul(4) < area {
            return false;
        }
        self.has_repainted = true;
        self.due = now + SETTLE;
        true
    }

    pub fn due(&self) -> Instant {
        self.due
    }

    pub fn since(&self) -> Instant {
        self.since
    }

    /// The toplevel was busy when due: looks again at `at`. A light/dark switch's is given up
    /// past the limit (false); a new scale's waits as long as it takes, the window drawn at the
    /// old scale meanwhile.
    pub fn postpone(&mut self, at: Instant) -> bool {
        if self.cause == Cause::Appearance && at >= self.since + WATCH_LIMIT {
            return false;
        }
        self.due = at;
        self.is_postponed = true;
        true
    }

    /// Whether it was busy when due before.
    pub fn is_postponed(&self) -> bool {
        self.is_postponed
    }
}

/// The size configured for a moment: a pixel shorter, or taller when the app may not be
/// shorter (its minimum) and may grow; `None` when neither fits. Heights only: a pixel
/// narrower could cross a width breakpoint of the page and change its layout for good.
pub(crate) fn temporary_size(
    size: (i32, i32),
    min_height: i32,
    max_height: i32,
    can_grow: bool,
) -> Option<(i32, i32)> {
    let (width, height) = size;
    if width <= 0 || height <= 0 {
        return None;
    }
    if height > min_height.max(1) {
        return Some((width, height - 1));
    }
    (can_grow && height < max_height).then_some((width, height + 1))
}

/// What a commit of the toplevel means while it is resized out of sight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seen {
    /// The shorter size, for nobody here. `restore` asks for the real size to be configured.
    Hidden { restore: bool },
    /// What the app showed before; it has not taken the shorter size yet.
    Unchanged,
    /// The app draws its real size again. `again` when it never drew the shorter one because
    /// this computer configured the window in between, and the size did not change either:
    /// the app still has to paint everything once.
    Done { again: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Due {
    Wait(Instant),
    /// The app took too long to draw the shorter size: configure the real one anyway.
    Restore,
    /// The app took too long to come back: stop hiding it.
    GiveUp,
}

/// One toplevel's hidden resize.
#[derive(Debug, Clone)]
pub(crate) struct Refresh {
    /// The size it had, and the one configured for a moment.
    size: (i32, i32),
    pub shorter: (i32, i32),
    shorter_serial: u32,
    restore_serial: Option<u32>,
    is_restored_by_host: bool,
    has_drawn_shorter: bool,
    is_hidden: bool,
    pub hidden_commits: u32,
    pub since: Instant,
    deadline: Instant,
    pub attempt: u8,
    pub cause: Cause,
}

impl Refresh {
    /// `serial` is the configure of the shorter size.
    pub fn new(
        size: (i32, i32),
        shorter: (i32, i32),
        serial: u32,
        attempt: u8,
        cause: Cause,
        now: Instant,
    ) -> Self {
        Self {
            size,
            shorter,
            shorter_serial: serial,
            restore_serial: None,
            is_restored_by_host: false,
            has_drawn_shorter: false,
            is_hidden: false,
            hidden_commits: 0,
            since: now,
            deadline: now + SHORTER_LIMIT,
            attempt,
            cause,
        }
    }

    /// Whether the app's last commit is one this computer must not see.
    pub fn is_hidden(&self) -> bool {
        self.is_hidden
    }

    /// The configure of the real size went out.
    pub fn restored(&mut self, serial: u32, now: Instant) {
        if self.restore_serial.is_none() {
            self.restore_serial = Some(serial);
            self.deadline = now + RESTORE_LIMIT;
        }
    }

    /// This computer configured the window meanwhile: its size is the real one.
    pub fn host_configured(&mut self, serial: u32, now: Instant) {
        if self.restore_serial.is_none() {
            self.is_restored_by_host = true;
        }
        self.restored(serial, now);
    }

    /// A commit that applied the configure `acked`, with the window now `drawn` (logical).
    pub fn commit(&mut self, acked: u32, drawn: (i32, i32)) -> Seen {
        if acked == self.shorter_serial {
            self.hide();
            self.has_drawn_shorter |= drawn == self.shorter;
            let restore = self.restore_serial.is_none() && self.has_drawn_shorter;
            return Seen::Hidden { restore };
        }
        if !is_after(acked, self.shorter_serial) {
            self.is_hidden = false;
            return Seen::Unchanged;
        }
        // An app that acknowledges before it draws may still show the shorter size.
        if drawn == self.shorter && !self.is_restored_by_host {
            self.hide();
            return Seen::Hidden { restore: false };
        }
        self.is_hidden = false;
        Seen::Done {
            again: self.is_restored_by_host && !self.has_drawn_shorter && drawn == self.size,
        }
    }

    pub fn due(&self, now: Instant) -> Due {
        if now < self.deadline {
            Due::Wait(self.deadline)
        } else if self.restore_serial.is_none() {
            Due::Restore
        } else {
            Due::GiveUp
        }
    }

    fn hide(&mut self) {
        self.is_hidden = true;
        self.hidden_commits = self.hidden_commits.saturating_add(1);
    }
}

/// Whether serial `a` went out after `b` (serials wrap).
fn is_after(a: u32, b: u32) -> bool {
    (a.wrapping_sub(b) as i32) > 0
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: (i32, i32) = (1200, 800);
    const SHORTER: (i32, i32) = (1200, 799);

    #[test]
    fn waits_for_a_large_repaint_then_settles() {
        let now = Instant::now();
        let mut watch = Watch::new(now);
        assert_eq!(watch.due(), now + REPAINT_LIMIT);
        let area = 2400 * 1600;
        assert!(!watch.commit(40 * 40, area, now + Duration::from_millis(50)));
        let repaint = now + Duration::from_millis(300);
        assert!(watch.commit(area - 400, area, repaint));
        assert_eq!(watch.due(), repaint + SETTLE);
        // Later repaints (transitions, the caret) do not push it back.
        assert!(!watch.commit(area, area, repaint + Duration::from_millis(500)));
        assert_eq!(watch.due(), repaint + SETTLE);
    }

    #[test]
    fn resizes_anyway_when_no_repaint_is_seen() {
        let now = Instant::now();
        let watch = Watch::new(now);
        assert!(watch.due() <= now + Duration::from_secs(10));
        assert!(!Watch::new(now).commit(0, 0, now));
    }

    #[test]
    fn gives_up_on_a_toplevel_busy_for_long() {
        let now = Instant::now();
        let mut watch = Watch::new(now);
        assert!(watch.postpone(now + Duration::from_secs(9)));
        assert_eq!(watch.due(), now + Duration::from_secs(9));
        assert!(!watch.postpone(now + WATCH_LIMIT));
    }

    #[test]
    fn a_new_scale_waits_for_a_busy_toplevel_as_long_as_it_takes() {
        let now = Instant::now();
        let mut watch = Watch::rescale(now);
        assert!(!watch.is_postponed());
        assert!(watch.postpone(now + WATCH_LIMIT * 4));
        assert_eq!(watch.due(), now + WATCH_LIMIT * 4);
        assert!(watch.is_postponed());
        assert_eq!(watch.cause, Cause::Scale);
        assert!(!Watch::new(now).is_postponed());
    }

    #[test]
    fn gives_a_new_scale_a_moment_and_ignores_repaints() {
        let now = Instant::now();
        let mut watch = Watch::rescale(now);
        assert_eq!(watch.cause, Cause::Scale);
        assert_eq!(watch.due(), now + RESCALE_SETTLE);
        let area = 2000 * 1250;
        assert!(!watch.commit(area, area, now + Duration::from_millis(100)));
        assert_eq!(watch.due(), now + RESCALE_SETTLE);
        assert_eq!(Watch::new(now).cause, Cause::Appearance);
        assert_eq!(Watch::again(now, 1, Cause::Scale).cause, Cause::Scale);
    }

    #[test]
    fn shortens_by_a_pixel_or_grows_at_the_minimum() {
        assert_eq!(temporary_size(SIZE, 0, 4096, true), Some(SHORTER));
        assert_eq!(temporary_size(SIZE, 799, 4096, true), Some(SHORTER));
        assert_eq!(temporary_size(SIZE, 800, 4096, true), Some((1200, 801)));
        assert_eq!(temporary_size(SIZE, 800, 800, true), None);
        assert_eq!(temporary_size(SIZE, 800, 4096, false), None);
        assert_eq!(temporary_size((1200, 1), 0, 4096, true), Some((1200, 2)));
        assert_eq!(temporary_size((0, 800), 0, 4096, true), None);
        assert_eq!(temporary_size((1200, 0), 0, 4096, true), None);
    }

    #[test]
    fn hides_the_shorter_size_and_restores_once_drawn() {
        let now = Instant::now();
        let mut refresh = Refresh::new(SIZE, SHORTER, 10, 0, Cause::Appearance, now);
        // Acknowledged with the old buffer first, then drawn.
        assert_eq!(refresh.commit(10, SIZE), Seen::Hidden { restore: false });
        assert!(refresh.is_hidden());
        assert_eq!(refresh.commit(10, SHORTER), Seen::Hidden { restore: true });
        refresh.restored(11, now);
        // More frames of the shorter size before the app takes the restore.
        assert_eq!(refresh.commit(10, SHORTER), Seen::Hidden { restore: false });
        assert_eq!(refresh.commit(11, SIZE), Seen::Done { again: false });
        assert!(!refresh.is_hidden());
        assert_eq!(refresh.hidden_commits, 3);
    }

    #[test]
    fn shows_commits_of_before_the_shorter_configure() {
        let now = Instant::now();
        let mut refresh = Refresh::new(SIZE, SHORTER, 10, 0, Cause::Appearance, now);
        assert_eq!(refresh.commit(9, SIZE), Seen::Unchanged);
        assert!(!refresh.is_hidden());
    }

    #[test]
    fn keeps_hiding_an_early_acknowledgement_of_the_restore() {
        let now = Instant::now();
        let mut refresh = Refresh::new(SIZE, SHORTER, 10, 0, Cause::Appearance, now);
        assert_eq!(refresh.commit(10, SHORTER), Seen::Hidden { restore: true });
        refresh.restored(11, now);
        assert_eq!(refresh.commit(11, SHORTER), Seen::Hidden { restore: false });
        assert_eq!(refresh.commit(11, SIZE), Seen::Done { again: false });
    }

    #[test]
    fn this_computers_configure_takes_over_and_asks_again() {
        let now = Instant::now();
        let mut refresh = Refresh::new(SIZE, SHORTER, 10, 0, Cause::Appearance, now);
        refresh.host_configured(11, now);
        assert_eq!(refresh.due(now), Due::Wait(now + RESTORE_LIMIT));
        // The app went straight to this computer's size: it never drew the shorter one.
        assert_eq!(refresh.commit(11, SIZE), Seen::Done { again: true });

        let mut refresh = Refresh::new(SIZE, SHORTER, 20, 0, Cause::Appearance, now);
        assert_eq!(refresh.commit(20, SHORTER), Seen::Hidden { restore: true });
        refresh.host_configured(21, now);
        assert_eq!(refresh.commit(21, (1300, 800)), Seen::Done { again: false });
    }

    #[test]
    fn shows_this_computers_size_even_when_it_is_the_shorter_one() {
        let now = Instant::now();
        let mut refresh = Refresh::new(SIZE, SHORTER, 10, 0, Cause::Appearance, now);
        refresh.host_configured(11, now);
        assert_eq!(refresh.commit(11, SHORTER), Seen::Done { again: false });
    }

    #[test]
    fn restores_then_gives_up_when_the_app_is_slow() {
        let now = Instant::now();
        let mut refresh = Refresh::new(SIZE, SHORTER, 10, 0, Cause::Appearance, now);
        assert_eq!(refresh.due(now), Due::Wait(now + SHORTER_LIMIT));
        assert_eq!(refresh.due(now + SHORTER_LIMIT), Due::Restore);
        let later = now + SHORTER_LIMIT;
        refresh.restored(11, later);
        assert_eq!(refresh.due(later), Due::Wait(later + RESTORE_LIMIT));
        assert_eq!(refresh.due(later + RESTORE_LIMIT), Due::GiveUp);
        // A second restore does not move the deadline.
        refresh.restored(12, later + RESTORE_LIMIT);
        assert_eq!(refresh.due(later + RESTORE_LIMIT), Due::GiveUp);
    }

    #[test]
    fn compares_serials_across_the_wrap() {
        let now = Instant::now();
        let mut refresh = Refresh::new(SIZE, SHORTER, u32::MAX, 0, Cause::Appearance, now);
        refresh.restored(0, now);
        assert_eq!(refresh.commit(u32::MAX - 1, SIZE), Seen::Unchanged);
        assert_eq!(refresh.commit(0, SIZE), Seen::Done { again: false });
    }
}
