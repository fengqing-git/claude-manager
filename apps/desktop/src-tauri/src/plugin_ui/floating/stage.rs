//! What a floating window does on screen. It shows once its page has painted. While the main
//! window asks the person to let someone operate this computer it is out of the way: above all
//! others, it could cover the question or its buttons. And while someone does operate this
//! computer it is higher by the app's bar, which says so in every window.

use crate::on_top::geometry::Rect;

/// How far a window may be from where it was put, in the system's own rounding.
const ROUNDING: f64 = 2.0;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) enum Stage {
    /// Its page has not painted.
    #[default]
    Blank,
    /// Its page has, and it has not been on screen yet.
    Painted,
    Shown(Spot),
    /// Out of the way, to come back to the same place.
    Away(Spot),
}

/// Where a window is, or comes back to.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Spot {
    pub(super) frame: Rect,
    /// There is room for the bar in it.
    pub(super) has_bar: bool,
    /// The person has put it there.
    pub(super) is_moved: bool,
}

/// What the windows have to go by at the moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Now {
    pub(super) is_asking: bool,
    pub(super) is_operated: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Step {
    /// For the first time, which the person is to notice.
    Appear(Rect),
    ComeBack(Rect),
    Move(Rect),
    Leave,
}

impl Stage {
    /// Its page has painted; false when that was known.
    pub(super) fn painted(&mut self) -> bool {
        let is_news = *self == Self::Blank;
        if is_news {
            *self = Self::Painted;
        }
        is_news
    }

    pub(super) fn spot(&self) -> Option<Spot> {
        match self {
            Self::Blank | Self::Painted => None,
            Self::Shown(spot) | Self::Away(spot) => Some(*spot),
        }
    }

    /// Where the system says it is, which tells whether the person has moved it since.
    pub(super) fn found_at(&mut self, frame: Rect) {
        if let Self::Shown(spot) = self {
            let is_elsewhere = (frame.x - spot.frame.x).abs() > ROUNDING
                || (frame.y - spot.frame.y).abs() > ROUNDING;
            spot.is_moved |= is_elsewhere;
            spot.frame = frame;
        }
    }

    /// What to do with the window now, if anything; taken as done. `place` is the new one it has
    /// to go to ([`super::layout`]). Nobody can tell that without a screen: the window still
    /// leaves and comes back then, and [`Self::is_behind`] with the rest.
    pub(super) fn step(&mut self, now: Now, place: Option<Rect>) -> Option<Step> {
        let has_bar = now.is_operated;
        let (stage, step) = match *self {
            Self::Blank => return None,
            Self::Painted | Self::Away(_) if now.is_asking => return None,
            Self::Shown(spot) if now.is_asking => (Self::Away(spot), Step::Leave),
            Self::Painted => {
                let frame = place?;
                let spot = Spot {
                    frame,
                    has_bar,
                    is_moved: false,
                };
                (Self::Shown(spot), Step::Appear(frame))
            }
            Self::Away(spot) => {
                let spot = place.map_or(spot, |frame| Spot {
                    frame,
                    has_bar,
                    ..spot
                });
                (Self::Shown(spot), Step::ComeBack(spot.frame))
            }
            Self::Shown(spot) => {
                let frame = place?;
                let spot = Spot {
                    frame,
                    has_bar,
                    ..spot
                };
                (Self::Shown(spot), Step::Move(frame))
            }
        };
        *self = stage;
        Some(step)
    }

    /// Whether something is left to do that takes a screen.
    pub(super) fn is_behind(&self, now: Now) -> bool {
        !now.is_asking
            && match self {
                Self::Blank | Self::Away(_) => false,
                Self::Painted => true,
                Self::Shown(spot) => spot.has_bar != now.is_operated,
            }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::on_top::geometry::tests::rect;

    pub(in crate::plugin_ui::floating) const QUIET: Now = Now {
        is_asking: false,
        is_operated: false,
    };
    pub(in crate::plugin_ui::floating) const ASKING: Now = Now {
        is_asking: true,
        is_operated: false,
    };
    pub(in crate::plugin_ui::floating) const OPERATED: Now = Now {
        is_asking: false,
        is_operated: true,
    };

    /// In the corner a first time, and 32 higher with the bar.
    fn step(stage: &mut Stage, now: Now) -> Option<Step> {
        let height = if now.is_operated { 264.0 } else { 232.0 };
        let place = match stage.spot() {
            None => Some(rect(1044.0, 54.0, 380.0, height)),
            Some(spot) if spot.has_bar != now.is_operated => Some(Rect {
                height,
                ..spot.frame
            }),
            Some(_) => None,
        };
        stage.step(now, place)
    }

    fn painted() -> Stage {
        let mut stage = Stage::default();
        stage.painted();
        stage
    }

    #[test]
    fn shows_once_its_page_has_painted() {
        let mut stage = Stage::default();
        assert_eq!(step(&mut stage, QUIET), None);
        stage.painted();
        let corner = rect(1044.0, 54.0, 380.0, 232.0);
        assert_eq!(step(&mut stage, QUIET), Some(Step::Appear(corner)));
        assert_eq!(stage.spot().map(|spot| spot.frame), Some(corner));
        // Said again, or after the wait for it: it is there already.
        stage.painted();
        assert_eq!(step(&mut stage, QUIET), None);
    }

    #[test]
    fn tells_a_move_of_the_persons_from_the_systems_rounding() {
        let mut stage = painted();
        step(&mut stage, QUIET);
        let is_moved = |stage: &Stage| stage.spot().is_some_and(|spot| spot.is_moved);
        stage.found_at(rect(1044.5, 53.0, 380.0, 232.0));
        assert!(!is_moved(&stage));
        stage.found_at(rect(1044.5, 80.0, 380.0, 232.0));
        assert!(is_moved(&stage));
        // It is theirs from then on, also where it has to change for the bar.
        stage.found_at(rect(1044.5, 80.0, 380.0, 232.0));
        step(&mut stage, OPERATED);
        assert!(is_moved(&stage));
    }

    #[test]
    fn is_away_while_the_person_is_asked_and_back_where_it_was_after_the_answer() {
        let mut stage = painted();
        step(&mut stage, QUIET);
        let moved = rect(200.0, 300.0, 380.0, 232.0);
        stage.found_at(moved);
        assert_eq!(step(&mut stage, ASKING), Some(Step::Leave));
        assert_eq!(step(&mut stage, ASKING), None);
        // Its place stays its own meanwhile.
        assert_eq!(stage.spot().map(|spot| spot.frame), Some(moved));
        // Declined, or nobody answered: back, without calling for the person again.
        assert_eq!(step(&mut stage, QUIET), Some(Step::ComeBack(moved)));
        assert_eq!(step(&mut stage, QUIET), None);
    }

    #[test]
    fn one_that_paints_during_the_question_waits_for_the_answer() {
        let mut stage = Stage::default();
        assert_eq!(step(&mut stage, ASKING), None);
        stage.painted();
        assert_eq!(step(&mut stage, ASKING), None);
        assert_eq!(stage.spot(), None);
        assert!(matches!(step(&mut stage, QUIET), Some(Step::Appear(_))));
    }

    #[test]
    fn makes_room_for_the_bar_while_someone_operates_this_computer() {
        let mut stage = painted();
        step(&mut stage, QUIET);
        let higher = rect(1044.0, 54.0, 380.0, 264.0);
        assert_eq!(step(&mut stage, OPERATED), Some(Step::Move(higher)));
        assert_eq!(step(&mut stage, OPERATED), None);
        let corner = rect(1044.0, 54.0, 380.0, 232.0);
        assert_eq!(step(&mut stage, QUIET), Some(Step::Move(corner)));
        // One that opens meanwhile has it from the start.
        assert_eq!(step(&mut painted(), OPERATED), Some(Step::Appear(higher)));
    }

    #[test]
    fn comes_back_with_the_bar_when_the_answer_let_someone_in() {
        let mut stage = painted();
        step(&mut stage, QUIET);
        step(&mut stage, ASKING);
        let higher = rect(1044.0, 54.0, 380.0, 264.0);
        assert_eq!(step(&mut stage, OPERATED), Some(Step::ComeBack(higher)));
        assert_eq!(step(&mut stage, OPERATED), None);
    }

    #[test]
    fn appears_once_there_is_a_screen_to_appear_on() {
        let mut stage = painted();
        assert_eq!(stage.step(QUIET, None), None);
        assert!(stage.is_behind(QUIET));
        assert!(!stage.is_behind(ASKING), "it waits for the answer then");
        assert!(matches!(step(&mut stage, QUIET), Some(Step::Appear(_))));
        assert!(!stage.is_behind(QUIET));
        assert!(!Stage::default().is_behind(QUIET), "it waits for its page");
    }

    #[test]
    fn leaves_and_comes_back_without_a_screen_and_fits_the_bar_later() {
        let mut stage = painted();
        step(&mut stage, QUIET);
        assert_eq!(stage.step(ASKING, None), Some(Step::Leave));
        let corner = rect(1044.0, 54.0, 380.0, 232.0);
        assert_eq!(stage.step(OPERATED, None), Some(Step::ComeBack(corner)));
        assert!(stage.is_behind(OPERATED));
        assert_eq!(stage.step(OPERATED, None), None);
        let higher = rect(1044.0, 54.0, 380.0, 264.0);
        assert_eq!(step(&mut stage, OPERATED), Some(Step::Move(higher)));
        assert!(!stage.is_behind(OPERATED));
    }
}
