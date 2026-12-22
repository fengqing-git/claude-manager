//! Which screen the notice window is on, and where on it. Pure geometry in global screen
//! coordinates (`on_top::geometry`).
//!
//! The window is as large as its pile of cards may ever get and lies flush in the bottom right
//! corner of the work area: cards that open, fold or leave move inside it, so the pile's bottom
//! and right edges stay where they are and nothing flickers. The page draws the cards from the
//! bottom up; what is left of the window is see-through and lets every click pass.

use crate::on_top::geometry::{Rect, Screen};

/// A card's width, in logical pixels (`notice.css`).
const CARD: f64 = 360.0;
/// Between the cards and the work area's edges.
const MARGIN: f64 = 16.0;
/// Room for the cards' shadow on the two sides away from the corner.
const SHADOW: f64 = 28.0;
/// Between the cards and a plugin's floating window.
const GAP: f64 = 12.0;
/// How much of the work area's height the pile takes at most.
const SHARE: f64 = 0.6;
/// Less room than this does not hold one open card with its buttons.
const LEAST: f64 = 320.0;

/// The screen most of the main window (at `main`) is on; without one, as when that screen was
/// unplugged, the main display, which is the one at the origin.
pub(super) fn screen_of(screens: &[Screen], main: Option<Rect>) -> Option<&Screen> {
    let shared = |screen: &Screen| main.map_or(0.0, |main| shared_area(&screen.bounds, &main));
    screens
        .iter()
        .filter(|screen| shared(screen) > 0.0)
        .max_by(|a, b| shared(a).total_cmp(&shared(b)))
        .or_else(|| {
            screens
                .iter()
                .find(|screen| screen.bounds.x == 0.0 && screen.bounds.y == 0.0)
        })
        .or_else(|| screens.first())
}

/// The window's frame on `screen`, with its cards clear of the plugins' floating windows at
/// `taken`: in the lowest gap that holds a card, else beside them.
pub(super) fn frame(screen: &Screen, taken: &[Rect]) -> Rect {
    let units = |logical: f64| (logical * screen.scale).round();
    let (card, margin, shadow, gap) = (units(CARD), units(MARGIN), units(SHADOW), units(GAP));
    let area = screen.work_area;
    let (top, bottom) = (area.y + margin, area.y + area.height - margin);
    let full = (area.height * SHARE).round();
    let least = units(LEAST).min(full);
    let corner = area.x + area.width - margin - card;

    let mut x = corner;
    let mut cards = None;
    // Each round moves past at least one of them, so there are no more rounds than windows.
    for _ in 0..=taken.len() {
        let mut beside: Vec<&Rect> = taken
            .iter()
            .filter(|other| other.x < x + card + gap && x < other.x + other.width + gap)
            .filter(|other| other.y < bottom + gap && top < other.y + other.height + gap)
            .collect();
        cards = lowest_gap(&mut beside, top, bottom, gap, least);
        if cards.is_some() {
            break;
        }
        let leftmost = beside.iter().map(|other| other.x);
        let next = leftmost.fold(f64::INFINITY, f64::min) - gap - card;
        if next < area.x + margin {
            break;
        }
        x = next;
    }
    // No room anywhere: the corner, over whatever is there.
    let (above, floor) = cards.unwrap_or_else(|| {
        x = corner;
        (top, bottom)
    });
    let height = full.min(floor - above);
    let window = Rect {
        x: x - shadow,
        y: floor - height - shadow,
        width: shadow + card + margin,
        height: shadow + height + margin,
    };
    whole(window.within(area))
}

/// The parts of a window as large as `window` that its cards are drawn on, their shadows included,
/// counted from its corner. `cards` are in the page's pixels, of which one is `scale` units.
pub(super) fn drawn(window: Rect, cards: &[Rect], scale: f64) -> Vec<Rect> {
    let inside = Rect {
        x: 0.0,
        y: 0.0,
        ..window
    };
    let part = |card: &Rect| {
        let around = Rect {
            x: (card.x - SHADOW) * scale,
            y: (card.y - SHADOW) * scale,
            width: (card.width + 2.0 * SHADOW) * scale,
            height: (card.height + 2.0 * SHADOW) * scale,
        };
        (shared_area(&around, &inside) > 0.0).then(|| around.within(inside))
    };
    cards.iter().filter_map(part).collect()
}

/// The lowest stretch between `top` and `bottom` that `others` leave free and that is at least
/// `least` high.
fn lowest_gap(
    others: &mut [&Rect],
    top: f64,
    bottom: f64,
    gap: f64,
    least: f64,
) -> Option<(f64, f64)> {
    others.sort_by(|a, b| (b.y + b.height).total_cmp(&(a.y + a.height)));
    let mut floor = bottom;
    for other in others {
        let above = other.y + other.height + gap;
        if floor - above >= least {
            return Some((above, floor));
        }
        floor = floor.min(other.y - gap);
    }
    (floor - top >= least).then_some((top, floor))
}

/// `frame` in whole units, no larger than it is.
fn whole(frame: Rect) -> Rect {
    let (left, top) = (frame.x.ceil(), frame.y.ceil());
    Rect {
        x: left,
        y: top,
        width: (frame.x + frame.width).floor() - left,
        height: (frame.y + frame.height).floor() - top,
    }
}

fn shared_area(one: &Rect, other: &Rect) -> f64 {
    let width = (one.x + one.width).min(other.x + other.width) - one.x.max(other.x);
    let height = (one.y + one.height).min(other.y + other.height) - one.y.max(other.y);
    width.max(0.0) * height.max(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::on_top::geometry::tests::{mac_screens, rect};

    fn screen(bounds: Rect, work_area: Rect, scale: f64) -> Screen {
        Screen {
            bounds,
            work_area,
            scale,
        }
    }

    /// A 1920×1080 display at 100 % with its taskbar at the bottom.
    fn windows_screen() -> Screen {
        screen(
            rect(0.0, 0.0, 1920.0, 1080.0),
            rect(0.0, 0.0, 1920.0, 1032.0),
            1.0,
        )
    }

    /// Where the cards may be in a window at `window`.
    fn cards(window: Rect, scale: f64) -> Rect {
        let units = |logical: f64| (logical * scale).round();
        rect(
            window.x + units(SHADOW),
            window.y + units(SHADOW),
            window.width - units(SHADOW) - units(MARGIN),
            window.height - units(SHADOW) - units(MARGIN),
        )
    }

    fn right(rect: Rect) -> f64 {
        rect.x + rect.width
    }

    fn bottom(rect: Rect) -> f64 {
        rect.y + rect.height
    }

    #[test]
    fn is_drawn_on_where_the_cards_and_their_shadows_are() {
        let window = rect(1516.0, 200.0, 606.0, 900.0);
        let pile = [
            rect(28.0, 300.0, 360.0, 200.0),
            rect(28.0, 508.0, 360.0, 60.0),
        ];
        // 150 %: the lower card's shadow ends with the window.
        assert_eq!(
            drawn(window, &pile, 1.5),
            [
                rect(0.0, 408.0, 606.0, 384.0),
                rect(0.0, 720.0, 606.0, 174.0),
            ]
        );
        assert!(drawn(window, &[], 1.5).is_empty());
        assert!(drawn(window, &[rect(28.0, 5000.0, 360.0, 60.0)], 1.5).is_empty());
    }

    #[test]
    fn follows_the_main_window_to_the_screen_most_of_it_is_on() {
        let screens = mac_screens();
        let on = |x: f64| screen_of(&screens, Some(rect(x, 100.0, 1200.0, 760.0))).unwrap();
        assert_eq!(on(100.0).bounds.x, 0.0);
        assert_eq!(on(-2000.0).bounds.x, -2560.0);
        // Across the edge between the two.
        assert_eq!(on(-500.0).bounds.x, 0.0);
        assert_eq!(on(-700.0).bounds.x, -2560.0);
        // Pushed down until its middle is below the screen it is still on.
        let low = screen_of(&screens, Some(rect(-900.0, 1300.0, 800.0, 760.0))).unwrap();
        assert_eq!(low.bounds.x, -2560.0);
    }

    #[test]
    fn goes_to_the_main_display_once_the_main_windows_screen_is_gone() {
        let [main, left] = [0, 1].map(|at| mac_screens()[at]);
        let further_left = screen(
            rect(-5120.0, 0.0, 2560.0, 1440.0),
            rect(-5120.0, 25.0, 2560.0, 1415.0),
            1.0,
        );
        let window = Some(rect(-4900.0, 200.0, 1200.0, 760.0));
        let before = [left, further_left, main];
        assert_eq!(screen_of(&before, window), Some(&further_left));
        // The one next to it is nearer, yet not the main one.
        assert_eq!(screen_of(&before[..1], window), Some(&left));
        assert_eq!(screen_of(&[left, main], window), Some(&main));
        // Nothing says where the main window is, or there is no screen at all.
        assert_eq!(screen_of(&before, None), Some(&main));
        assert_eq!(screen_of(&[], window), None);
    }

    #[test]
    fn fills_the_corner_beside_the_dock_wherever_the_dock_is() {
        let bounds = rect(0.0, 0.0, 1512.0, 982.0);
        for (name, area, expected) in [
            (
                "at the bottom",
                rect(0.0, 38.0, 1512.0, 870.0),
                rect(1108.0, 342.0, 404.0, 566.0),
            ),
            (
                "on the right",
                rect(0.0, 38.0, 1432.0, 944.0),
                rect(1028.0, 372.0, 404.0, 610.0),
            ),
            (
                "on the left",
                rect(80.0, 38.0, 1432.0, 944.0),
                rect(1108.0, 372.0, 404.0, 610.0),
            ),
            (
                "hidden",
                rect(0.0, 38.0, 1512.0, 940.0),
                rect(1108.0, 370.0, 404.0, 608.0),
            ),
        ] {
            let window = frame(&screen(bounds, area, 1.0), &[]);
            assert_eq!(window, expected, "{name}");
            assert_eq!(right(window), right(area), "{name}");
            assert_eq!(bottom(window), bottom(area), "{name}");
        }
    }

    #[test]
    fn fills_the_corner_beside_the_taskbar_in_the_pixels_of_that_screen() {
        // At 150 %, to the right of another display.
        let high = screen(
            rect(1920.0, 0.0, 3840.0, 2160.0),
            rect(1920.0, 0.0, 3840.0, 2088.0),
            1.5,
        );
        assert_eq!(frame(&high, &[]), rect(5154.0, 769.0, 606.0, 1319.0));
        let bounds = rect(0.0, 0.0, 1920.0, 1080.0);
        for (name, area) in [
            ("at the bottom", rect(0.0, 0.0, 1920.0, 1032.0)),
            ("at the top", rect(0.0, 48.0, 1920.0, 1032.0)),
            ("on the right", rect(0.0, 0.0, 1858.0, 1080.0)),
            ("on the left", rect(62.0, 0.0, 1858.0, 1080.0)),
            ("hidden", bounds),
        ] {
            for scale in [1.0, 1.25, 1.75] {
                let window = frame(&screen(bounds, area, scale), &[]);
                assert_eq!(right(window), right(area), "{name}, {scale}");
                assert_eq!(bottom(window), bottom(area), "{name}, {scale}");
                assert_eq!(window.x.fract(), 0.0, "{name}, {scale}");
                assert_eq!(window.y.fract(), 0.0, "{name}, {scale}");
            }
        }
    }

    #[test]
    fn the_pile_takes_six_tenths_of_the_work_area_at_most() {
        for screen in [mac_screens()[0], mac_screens()[1], windows_screen()] {
            let height = cards(frame(&screen, &[]), screen.scale).height;
            assert_eq!(height, (screen.work_area.height * 0.6).round());
        }
    }

    #[test]
    fn stays_inside_a_work_area_smaller_than_itself() {
        let tiny = screen(
            rect(0.0, 0.0, 300.0, 200.0),
            rect(0.0, 24.0, 300.0, 176.0),
            1.0,
        );
        let window = frame(&tiny, &[]);
        assert_eq!((window.x, right(window)), (0.0, 300.0));
        assert!(window.y >= 24.0 && bottom(window) == 200.0, "{window:?}");
    }

    #[test]
    fn stands_on_a_plugins_window_that_has_the_corner() {
        let screen = windows_screen();
        let float = rect(1524.0, 784.0, 380.0, 232.0);
        let cards = cards(frame(&screen, &[float]), 1.0);
        assert_eq!(cards, rect(1544.0, 153.0, 360.0, 619.0));
        assert_eq!(bottom(cards), float.y - GAP);
    }

    #[test]
    fn goes_beside_plugin_windows_that_leave_no_room_above_them() {
        let screen = windows_screen();
        let floats = [784.0, 540.0, 296.0].map(|y| rect(1524.0, y, 380.0, 232.0));
        let beside = cards(frame(&screen, &floats), 1.0);
        assert_eq!(right(beside), 1524.0 - GAP);
        assert_eq!(bottom(beside), 1032.0 - MARGIN);
        assert_eq!(beside.height, 619.0);
    }

    #[test]
    fn stays_below_plugin_windows_that_hang_from_the_top() {
        let screen = mac_screens()[0];
        let floats = [54.0, 298.0, 542.0].map(|y| rect(1116.0, y, 380.0, 232.0));
        // One does not reach it; two make it lower.
        assert_eq!(frame(&screen, &floats[..1]), {
            let cut = frame(&screen, &[]);
            assert!(cards(cut, 1.0).y > bottom(floats[0]) + GAP);
            cut
        });
        let below = cards(frame(&screen, &floats[..2]), 1.0);
        assert_eq!((below.y, bottom(below)), (542.0, 892.0));
        // Three leave no card's height anywhere in that column.
        let beside = cards(frame(&screen, &floats), 1.0);
        assert_eq!(right(beside), 1116.0 - GAP);
        assert_eq!(bottom(beside), 892.0);
    }

    #[test]
    fn never_covers_a_plugins_window_while_there_is_room_elsewhere() {
        let screen = windows_screen();
        let overlap = |one: Rect, other: Rect| shared_area(&one, &other) > 0.0;
        for step in 0..20 {
            // Wherever the person has dragged it.
            let at = f64::from(step) * 40.0;
            for x in [900.0, 1300.0, 1524.0, 1700.0] {
                let float = rect(x, at, 380.0, 232.0);
                let window = frame(&screen, &[float]);
                assert!(!overlap(cards(window, 1.0), float), "{float:?}");
                assert!(right(window) <= 1920.0 && window.x >= 0.0, "{float:?}");
                assert!(cards(window, 1.0).height >= LEAST, "{float:?}");
            }
        }
    }

    #[test]
    fn takes_the_corner_over_plugin_windows_that_leave_no_room_at_all() {
        let narrow = screen(
            rect(0.0, 0.0, 600.0, 800.0),
            rect(0.0, 0.0, 600.0, 760.0),
            1.0,
        );
        let floats = [512.0, 268.0].map(|y| rect(204.0, y, 380.0, 232.0));
        let window = frame(&narrow, &floats);
        assert_eq!((right(window), bottom(window)), (600.0, 760.0));
    }

    #[test]
    fn a_plugins_window_on_the_next_screen_is_not_in_the_way() {
        let screens = mac_screens();
        let next_door = rect(16.0, 676.0, 380.0, 232.0);
        assert_eq!(frame(&screens[1], &[next_door]), frame(&screens[1], &[]));
    }
}
