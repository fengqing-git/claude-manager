//! Whether the notice window is on screen. It is there while its page draws cards and nothing
//! holds it back; it comes and goes, and changes places, without ever taking the keyboard.

use std::time::{Duration, Instant};

use crate::on_top::geometry::Rect;

/// A yes given sooner than this after the cards came under the pointer was meant for what lay
/// there before.
const SETTLES_AFTER: Duration = Duration::from_millis(600);

/// What the window has to go by at the moment.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Now {
    /// The page draws at least one card.
    pub(super) has_cards: bool,
    /// The main window asks whether to let someone operate this computer, which a window above
    /// all others could cover.
    pub(super) is_asking: bool,
    /// Nobody would see it, or it would come up in the middle of a game or a presentation.
    pub(super) is_away: bool,
}

impl Now {
    fn shows(self) -> bool {
        self.has_cards && !self.is_asking && !self.is_away
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Step {
    Appear(Rect),
    Move(Rect),
    Leave,
}

#[derive(Debug, Default)]
pub(super) struct Stage {
    shown: Option<Shown>,
}

#[derive(Debug, Clone, Copy)]
struct Shown {
    /// Where it was sent.
    frame: Rect,
    /// Where it was then found, which may not be quite there.
    found: Option<Rect>,
    since: Instant,
}

impl Stage {
    /// What to do with the window now, if anything; taken as done. `place` is where it goes,
    /// which nobody can tell without a screen: it stays as it is then.
    pub(super) fn step(&mut self, now: Now, place: Option<Rect>, at: Instant) -> Option<Step> {
        if !now.shows() {
            return self.shown.take().map(|_| Step::Leave);
        }
        let frame = place?;
        let step = match self.shown {
            Some(shown) if shown.frame == frame => return None,
            Some(_) => Step::Move(frame),
            None => Step::Appear(frame),
        };
        self.shown = Some(Shown {
            frame,
            found: None,
            since: at,
        });
        Some(step)
    }

    /// The window is at `frame`. When that is not where it was found the last time, the system
    /// has moved it, as it does when a display goes: the next step takes it back.
    pub(super) fn found_at(&mut self, frame: Rect) {
        let Some(shown) = &mut self.shown else {
            return;
        };
        match shown.found {
            Some(found) if found != frame => {
                shown.frame = frame;
                shown.found = None;
            }
            _ => shown.found = Some(frame),
        }
    }

    /// The window is no more.
    pub(super) fn gone(&mut self) {
        self.shown = None;
    }

    pub(super) fn frame(&self) -> Option<Rect> {
        self.shown.map(|shown| shown.frame)
    }

    /// Whether the cards have been where they are for long enough to be read.
    pub(super) fn is_settled(&self, at: Instant) -> bool {
        self.shown
            .is_some_and(|shown| at.duration_since(shown.since) >= SETTLES_AFTER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::on_top::geometry::tests::rect;

    const CARDS: Now = Now {
        has_cards: true,
        is_asking: false,
        is_away: false,
    };

    fn corner() -> Rect {
        rect(1108.0, 342.0, 404.0, 566.0)
    }

    #[test]
    fn shows_while_there_are_cards_and_nothing_holds_it_back() {
        let at = Instant::now();
        let mut stage = Stage::default();
        assert_eq!(stage.step(Now::default(), Some(corner()), at), None);
        let appeared = stage.step(CARDS, Some(corner()), at);
        assert_eq!(appeared, Some(Step::Appear(corner())));
        // Another card, or one less: the window stays as it is.
        assert_eq!(stage.step(CARDS, Some(corner()), at), None);
        assert_eq!(stage.frame(), Some(corner()));
        let left = stage.step(Now::default(), Some(corner()), at);
        assert_eq!(left, Some(Step::Leave));
        assert_eq!(stage.step(Now::default(), Some(corner()), at), None);
        assert_eq!(stage.frame(), None);
    }

    #[test]
    fn makes_way_for_the_main_windows_question_and_for_a_presentation() {
        let at = Instant::now();
        for held in [
            Now {
                is_asking: true,
                ..CARDS
            },
            Now {
                is_away: true,
                ..CARDS
            },
        ] {
            let mut stage = Stage::default();
            assert_eq!(stage.step(held, Some(corner()), at), None);
            stage.step(CARDS, Some(corner()), at);
            assert_eq!(stage.step(held, Some(corner()), at), Some(Step::Leave));
            let back = stage.step(CARDS, Some(corner()), at);
            assert_eq!(back, Some(Step::Appear(corner())));
        }
    }

    #[test]
    fn moves_with_the_screen_and_waits_while_there_is_none() {
        let at = Instant::now();
        let mut stage = Stage::default();
        assert_eq!(stage.step(CARDS, None, at), None);
        stage.step(CARDS, Some(corner()), at);
        assert_eq!(stage.step(CARDS, None, at), None);
        assert_eq!(stage.frame(), Some(corner()));
        let other = rect(-404.0, 874.0, 404.0, 566.0);
        let moved = stage.step(CARDS, Some(other), at);
        assert_eq!(moved, Some(Step::Move(other)));
        // It leaves whether or not there is a screen.
        assert_eq!(stage.step(Now::default(), None, at), Some(Step::Leave));
    }

    #[test]
    fn goes_back_where_it_belongs_after_the_system_moved_it() {
        let at = Instant::now();
        let mut stage = Stage::default();
        stage.found_at(corner());
        assert_eq!(
            stage.step(CARDS, Some(corner()), at),
            Some(Step::Appear(corner()))
        );
        // The system may put it down a little elsewhere: that is where it stays.
        let nearby = rect(1108.0, 341.0, 404.0, 566.0);
        for _ in 0..3 {
            stage.found_at(nearby);
            assert_eq!(stage.step(CARDS, Some(corner()), at), None);
        }
        stage.found_at(rect(-404.0, 341.0, 404.0, 566.0));
        assert_eq!(
            stage.step(CARDS, Some(corner()), at),
            Some(Step::Move(corner()))
        );
        stage.found_at(nearby);
        assert_eq!(stage.step(CARDS, Some(corner()), at), None);
    }

    #[test]
    fn has_settled_a_moment_after_it_last_appeared_or_moved() {
        let start = Instant::now();
        let after = |millis: u64| start + Duration::from_millis(millis);
        let mut stage = Stage::default();
        assert!(!stage.is_settled(after(5000)), "it is not there");
        stage.step(CARDS, Some(corner()), start);
        assert!(!stage.is_settled(after(599)));
        assert!(stage.is_settled(after(600)));
        stage.step(CARDS, Some(corner()), after(700));
        assert!(stage.is_settled(after(700)), "it did not move");
        let other = rect(-404.0, 874.0, 404.0, 566.0);
        stage.step(CARDS, Some(other), after(1000));
        assert!(!stage.is_settled(after(1500)));
        assert!(stage.is_settled(after(1600)));
    }
}
