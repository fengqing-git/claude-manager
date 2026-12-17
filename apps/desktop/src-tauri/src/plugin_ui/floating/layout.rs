//! Where floating windows go as they appear, and as the app's bar comes over their strips or
//! leaves: those in a corner line up from it again, so that none covers another, and one the
//! person has put somewhere stays there. Pure, as [`place`] is.

use cm_proto::FloatingCorner;

use super::place;
use super::stage::{Now, Stage};
use crate::on_top::geometry::{Rect, Screen, pick};

/// A window, as far as its place goes.
pub(super) struct Tile {
    /// Its page's size.
    pub(super) size: (u32, u32),
    pub(super) corner: FloatingCorner,
    pub(super) stage: Stage,
}

/// The new place of each of `tiles` that has to go to one now: those that appear, on the screen
/// `target`, and those whose height has to change with the bar, on the screen they are on.
pub(super) fn places(
    tiles: &[Tile],
    now: Now,
    screens: &[Screen],
    target: Option<&Screen>,
) -> Vec<Option<Rect>> {
    let mut places = vec![None; tiles.len()];
    if now.is_asking {
        return places;
    }
    let has_bar = now.is_operated;
    let mut taken = Vec::new();
    let mut lined_up = Vec::new();
    for (at, tile) in tiles.iter().enumerate() {
        let Some(spot) = tile.stage.spot() else {
            continue;
        };
        match pick(screens, spot.frame.centre()) {
            Some(screen) if spot.has_bar != has_bar && !spot.is_moved => {
                let depth = place::depth(spot.frame, screen, tile.corner);
                lined_up.push((depth, at, screen));
            }
            Some(screen) if spot.has_bar != has_bar => {
                let frame = place::with_bar(spot.frame, screen, tile.corner, has_bar);
                taken.push(frame);
                places[at] = Some(frame);
            }
            _ => taken.push(spot.frame),
        }
    }
    // The one nearest its corner first, each clear of those before it.
    lined_up.sort_by(|(one, ..), (other, ..)| one.total_cmp(other));
    let appearing = tiles
        .iter()
        .enumerate()
        .filter(|(_, tile)| tile.stage == Stage::Painted)
        .filter_map(|(at, _)| Some((at, target?)));
    let in_order = lined_up.into_iter().map(|(_, at, screen)| (at, screen));
    for (at, screen) in in_order.chain(appearing) {
        let tile = &tiles[at];
        let frame = place::frame(screen, tile.size, has_bar, tile.corner, &taken);
        taken.push(frame);
        places[at] = Some(frame);
    }
    places
}

#[cfg(test)]
mod tests {
    use super::super::stage::tests::{ASKING, OPERATED, QUIET};
    use super::*;
    use crate::on_top::geometry::tests::{mac_screens, rect};

    const CORNERS: [FloatingCorner; 2] = [FloatingCorner::TopRight, FloatingCorner::BottomRight];

    /// A 1440×900 point MacBook Air with the Dock, and a 150% Windows display with the taskbar.
    fn screens() -> [Screen; 2] {
        let mac = Screen {
            bounds: rect(0.0, 0.0, 1440.0, 900.0),
            work_area: rect(0.0, 25.0, 1440.0, 805.0),
            scale: 1.0,
        };
        let windows = Screen {
            bounds: rect(0.0, 0.0, 2880.0, 1800.0),
            work_area: rect(0.0, 0.0, 2880.0, 1728.0),
            scale: 1.5,
        };
        [mac, windows]
    }

    struct Desk {
        screen: Screen,
        corner: FloatingCorner,
        tiles: Vec<Tile>,
    }

    impl Desk {
        /// `count` windows in `corner`, opened one after the other.
        fn with(screen: Screen, corner: FloatingCorner, count: usize) -> Self {
            let mut desk = Self {
                screen,
                corner,
                tiles: Vec::new(),
            };
            for _ in 0..count {
                desk.open();
                desk.settle(QUIET);
            }
            desk
        }

        /// One more, ready to appear.
        fn open(&mut self) {
            let mut stage = Stage::default();
            stage.painted();
            self.tiles.push(Tile {
                size: (380, 196),
                corner: self.corner,
                stage,
            });
        }

        /// What [`super::super::arrange_now`] does.
        fn settle(&mut self, now: Now) {
            let screens = [self.screen];
            let places = places(&self.tiles, now, &screens, screens.first());
            for (tile, place) in self.tiles.iter_mut().zip(places) {
                tile.stage.step(now, place);
            }
        }

        fn frames(&self) -> Vec<Rect> {
            let spots = self.tiles.iter().map(|tile| tile.stage.spot());
            spots.map(|spot| spot.expect("on screen").frame).collect()
        }

        /// How far apart two windows one above the other are, in logical pixels.
        fn gap(&self, one: usize, other: usize) -> f64 {
            let frames = self.frames();
            let (mut upper, mut lower) = (frames[one], frames[other]);
            if upper.y > lower.y {
                std::mem::swap(&mut upper, &mut lower);
            }
            (lower.y - upper.y - upper.height) / self.screen.scale
        }
    }

    #[test]
    fn two_windows_line_up_again_as_the_bar_comes_and_leaves() {
        for screen in screens() {
            for corner in CORNERS {
                let mut desk = Desk::with(screen, corner, 2);
                let before = desk.frames();
                assert_eq!(desk.gap(0, 1), 12.0, "{corner:?}");

                desk.settle(OPERATED);
                let with_bar = desk.frames();
                for (one, higher) in before.iter().zip(&with_bar) {
                    assert_eq!(higher.height, one.height + 32.0 * screen.scale);
                }
                assert_eq!(desk.gap(0, 1), 12.0, "{corner:?}");
                let mut alone = Desk::with(screen, corner, 1);
                alone.settle(OPERATED);
                assert_eq!(alone.frames(), with_bar[..1], "the first in the corner");

                desk.settle(QUIET);
                assert_eq!(desk.frames(), before, "{corner:?}");
            }
        }
    }

    #[test]
    fn lines_up_by_where_they_are_and_not_by_their_age() {
        let mut desk = Desk::with(screens()[0], FloatingCorner::TopRight, 3);
        // The first one closed, and the next took its place in the corner.
        desk.tiles.remove(0);
        desk.open();
        desk.settle(QUIET);
        desk.settle(OPERATED);
        let frames = desk.frames();
        assert!(frames[2].y < frames[0].y && frames[0].y < frames[1].y);
        assert_eq!((desk.gap(2, 0), frames[2].y), (12.0, 25.0 + 16.0));
    }

    #[test]
    fn one_the_person_has_moved_stays_and_the_others_line_up_without_it() {
        for corner in CORNERS {
            let mut desk = Desk::with(mac_screens()[0], corner, 3);
            let corner_place = desk.frames()[0];
            let aside = Rect {
                x: 200.0,
                y: 300.0,
                ..corner_place
            };
            desk.tiles[0].stage.found_at(aside);

            desk.settle(OPERATED);
            let frames = desk.frames();
            assert_eq!((frames[0].x, frames[0].height), (200.0, 264.0));
            let is_top = corner == FloatingCorner::TopRight;
            let edge = |frame: Rect| {
                if is_top {
                    frame.y
                } else {
                    frame.y + frame.height
                }
            };
            assert_eq!(edge(frames[0]), edge(aside), "the edge by its corner");
            assert_eq!(edge(frames[1]), edge(corner_place), "up into the corner");
            assert_eq!(desk.gap(1, 2), 12.0);

            desk.settle(QUIET);
            assert_eq!(desk.frames()[0], aside);
        }
    }

    #[test]
    fn the_first_without_room_covers_the_one_before_it_only_in_part() {
        for corner in CORNERS {
            let mut desk = Desk::with(screens()[0], corner, 3);
            let before = desk.frames();
            desk.settle(OPERATED);
            assert_eq!(desk.gap(0, 1), 12.0);
            let overlap = -desk.gap(1, 2);
            assert!((1.0..60.0).contains(&overlap), "{overlap}");
            desk.settle(QUIET);
            assert_eq!(desk.frames(), before);
        }
    }

    #[test]
    fn comes_back_lined_up_when_the_answer_let_someone_in() {
        let mut desk = Desk::with(screens()[0], FloatingCorner::TopRight, 2);
        desk.settle(ASKING);
        let is_away = |tile: &Tile| matches!(tile.stage, Stage::Away(_));
        assert!(desk.tiles.iter().all(is_away));
        desk.settle(OPERATED);
        assert_eq!(desk.frames()[1].height, 264.0);
        assert_eq!(desk.gap(0, 1), 12.0);
    }

    #[test]
    fn one_that_appears_meanwhile_goes_clear_of_the_others_new_places() {
        let mut desk = Desk::with(mac_screens()[0], FloatingCorner::TopRight, 1);
        desk.open();
        desk.settle(OPERATED);
        assert_eq!(desk.gap(0, 1), 12.0);
    }

    #[test]
    fn nothing_has_a_place_without_a_screen() {
        let desk = Desk::with(screens()[0], FloatingCorner::TopRight, 2);
        assert_eq!(places(&desk.tiles, OPERATED, &[], None), [None, None]);
    }
}
