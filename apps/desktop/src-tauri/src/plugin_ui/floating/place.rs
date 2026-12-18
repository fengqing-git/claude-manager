//! Where a floating window goes: a corner of a screen's work area, further in when another one is
//! there already. Pure geometry in global screen coordinates (`on_top::geometry`).

use cm_proto::FloatingCorner;

use crate::on_top::geometry::{Rect, Screen};

/// The strip the app draws above the page, in logical pixels (`--floating-header` in
/// `FloatingWindow.module.css`).
pub(super) const HEADER: f64 = 36.0;
/// The app's bar above that strip while someone else operates this computer
/// (`--floating-bar` there).
pub(super) const BAR: f64 = 32.0;
/// Between the window and the work area's edges.
const MARGIN: f64 = 16.0;
/// Between two windows in one corner.
const GAP: f64 = 12.0;

/// The corner itself, where the manifest left it to the app: where the system shows its own
/// notifications.
fn resolve(corner: FloatingCorner, is_windows: bool) -> FloatingCorner {
    match corner {
        FloatingCorner::Auto if is_windows => FloatingCorner::BottomRight,
        FloatingCorner::Auto => FloatingCorner::TopRight,
        corner => corner,
    }
}

/// Whether a window in `corner` hangs from the top of the screen.
fn is_top(corner: FloatingCorner) -> bool {
    !matches!(
        corner,
        FloatingCorner::BottomLeft | FloatingCorner::BottomRight
    )
}

/// The frame of a window for a page of `size`, with the app's strip and perhaps its bar above
/// that, in `corner` of `screen`, clear of the windows at `taken`; without room for that, as far
/// in as the screen goes.
pub(super) fn frame(
    screen: &Screen,
    size: (u32, u32),
    has_bar: bool,
    corner: FloatingCorner,
    taken: &[Rect],
) -> Rect {
    frame_on(screen, size, has_bar, resolve(corner, cfg!(windows)), taken)
}

fn frame_on(
    screen: &Screen,
    (width, height): (u32, u32),
    has_bar: bool,
    corner: FloatingCorner,
    taken: &[Rect],
) -> Rect {
    let units = |logical: f64| (logical * screen.scale).round();
    let area = screen.work_area;
    let (margin, gap) = (units(MARGIN), units(GAP));
    let width = units(f64::from(width)).min(area.width);
    let above_page = HEADER + if has_bar { BAR } else { 0.0 };
    let height = units(f64::from(height) + above_page).min(area.height);
    let is_left = matches!(corner, FloatingCorner::TopLeft | FloatingCorner::BottomLeft);
    let is_top = is_top(corner);
    let x = if is_left {
        area.x + margin
    } else {
        area.x + area.width - width - margin
    };
    let mut y = if is_top {
        area.y + margin
    } else {
        area.y + area.height - height - margin
    };
    let (rightmost, lowest) = (area.x + area.width - width, area.y + area.height - height);
    let at = |y: f64| Rect {
        x: x.round().min(rightmost).max(area.x),
        y: y.round().min(lowest).max(area.y),
        width,
        height,
    };
    // Each step moves past one of them, so there are no more steps than windows.
    for _ in taken {
        let Some(other) = taken.iter().find(|other| overlap(&at(y), other, gap)) else {
            break;
        };
        y = if is_top {
            other.y + other.height + gap
        } else {
            other.y - gap - height
        };
    }
    at(y)
}

/// How far into `screen` a window at `frame` is from the edge its corner is at.
pub(super) fn depth(frame: Rect, screen: &Screen, corner: FloatingCorner) -> f64 {
    let area = screen.work_area;
    if is_top(resolve(corner, cfg!(windows))) {
        frame.y - area.y
    } else {
        area.y + area.height - frame.y - frame.height
    }
}

/// Where a window at `frame` goes as the app's bar comes over its strip, or leaves: the edge away
/// from its corner moves, and the window stays on the screen, wherever the person has put it.
pub(super) fn with_bar(
    frame: Rect,
    screen: &Screen,
    corner: FloatingCorner,
    has_bar: bool,
) -> Rect {
    let is_top = is_top(resolve(corner, cfg!(windows)));
    with_bar_at(frame, screen, is_top, has_bar)
}

fn with_bar_at(frame: Rect, screen: &Screen, is_top: bool, has_bar: bool) -> Rect {
    let bar = (BAR * screen.scale).round();
    let by = if has_bar { bar } else { -bar };
    let area = screen.work_area;
    let height = frame.height + by;
    let y = if is_top { frame.y } else { frame.y - by };
    let lowest = area.y + area.height - height;
    Rect {
        y: y.min(lowest).max(area.y),
        height,
        ..frame
    }
}

/// Whether the two are closer than `gap`.
fn overlap(one: &Rect, other: &Rect, gap: f64) -> bool {
    one.x < other.x + other.width + gap
        && other.x < one.x + one.width + gap
        && one.y < other.y + other.height + gap
        && other.y < one.y + one.height + gap
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::on_top::geometry::tests::{mac_screens, rect};

    const SIZE: (u32, u32) = (380, 196);

    /// As [`super::frame_on`], with nothing but the strip above the page.
    fn frame_on(screen: &Screen, size: (u32, u32), corner: FloatingCorner, taken: &[Rect]) -> Rect {
        super::frame_on(screen, size, false, corner, taken)
    }

    /// A 150% display to the right of a 100% one, with a taskbar 72 pixels high.
    fn windows_screen() -> Screen {
        Screen {
            bounds: rect(1920.0, 0.0, 3840.0, 2160.0),
            work_area: rect(1920.0, 0.0, 3840.0, 2088.0),
            scale: 1.5,
        }
    }

    #[test]
    fn the_app_picks_the_corner_of_the_systems_own_notifications() {
        let auto = FloatingCorner::Auto;
        assert_eq!(resolve(auto, false), FloatingCorner::TopRight);
        assert_eq!(resolve(auto, true), FloatingCorner::BottomRight);
        let chosen = FloatingCorner::BottomLeft;
        assert_eq!(resolve(chosen, false), chosen);
    }

    #[test]
    fn sits_in_the_corner_below_the_menu_bar_with_room_for_the_header() {
        let screens = mac_screens();
        let frame = frame_on(&screens[0], SIZE, FloatingCorner::TopRight, &[]);
        assert_eq!(
            frame,
            rect(1512.0 - 380.0 - 16.0, 38.0 + 16.0, 380.0, 196.0 + 36.0)
        );
        // A screen left of the main one.
        let left = frame_on(&screens[1], SIZE, FloatingCorner::TopLeft, &[]);
        assert_eq!((left.x, left.y), (-2560.0 + 16.0, 25.0 + 16.0));
    }

    #[test]
    fn counts_in_the_pixels_of_the_screen_it_lands_on() {
        let frame = frame_on(&windows_screen(), SIZE, FloatingCorner::BottomRight, &[]);
        assert_eq!(
            frame,
            rect(
                1920.0 + 3840.0 - 570.0 - 24.0,
                2088.0 - 348.0 - 24.0,
                570.0,
                348.0
            )
        );
    }

    #[test]
    fn stacks_away_from_the_corner_and_fills_a_place_left_free() {
        let screen = &mac_screens()[0];
        let place = |corner, taken: &[Rect]| frame_on(screen, SIZE, corner, taken);
        let top = FloatingCorner::TopRight;
        let first = place(top, &[]);
        let second = place(top, &[first]);
        assert_eq!(second.y, first.y + first.height + 12.0);
        let third = place(top, &[second, first]);
        assert_eq!(third.y, second.y + second.height + 12.0);
        assert_eq!(place(top, &[second, third]), first, "the first one closed");

        let bottom = FloatingCorner::BottomRight;
        let lowest = place(bottom, &[]);
        assert_eq!(place(bottom, &[lowest]).y, lowest.y - 12.0 - lowest.height);
        // Another corner's is in nobody's way.
        assert_eq!(place(FloatingCorner::TopLeft, &[first]).y, first.y);
    }

    #[test]
    fn has_room_for_the_bar_from_the_start_or_makes_it_away_from_the_corner() {
        let screens = [mac_screens()[0], windows_screen()];
        for screen in &screens {
            let bar = 32.0 * screen.scale;
            for corner in [FloatingCorner::TopRight, FloatingCorner::BottomRight] {
                let is_top = corner == FloatingCorner::TopRight;
                let without = frame_on(screen, SIZE, corner, &[]);
                let with = super::frame_on(screen, SIZE, true, corner, &[]);
                assert_eq!(with.height, without.height + bar);
                assert_eq!(with_bar_at(without, screen, is_top, true), with);
                assert_eq!(with_bar_at(with, screen, is_top, false), without);
            }
        }
    }

    #[test]
    fn the_bar_never_pushes_a_window_off_the_screen() {
        let screen = &mac_screens()[0];
        // The person has put it at the very bottom, or at the very top.
        let low = rect(40.0, 908.0 - 232.0, 380.0, 232.0);
        assert_eq!(
            with_bar_at(low, screen, true, true),
            rect(40.0, 908.0 - 264.0, 380.0, 264.0)
        );
        let high = rect(40.0, 38.0, 380.0, 232.0);
        assert_eq!(
            with_bar_at(high, screen, false, true),
            rect(40.0, 38.0, 380.0, 264.0)
        );
    }

    #[test]
    fn goes_as_far_in_as_the_screen_does_when_that_is_full() {
        let screen = &mac_screens()[0];
        for corner in [FloatingCorner::TopRight, FloatingCorner::BottomRight] {
            let mut taken: Vec<Rect> = Vec::new();
            for _ in 0..3 {
                taken.push(frame_on(screen, SIZE, corner, &taken));
            }
            let crowded = frame_on(screen, SIZE, corner, &taken);
            let far_end = if corner == FloatingCorner::TopRight {
                908.0 - 232.0
            } else {
                38.0
            };
            assert_eq!(crowded.y, far_end);
            assert!(!taken.contains(&crowded), "it covers none of them whole");
        }
    }

    #[test]
    fn never_leaves_a_tiny_work_area() {
        let tiny = Screen {
            bounds: rect(100.0, 100.0, 300.0, 80.0),
            work_area: rect(100.0, 100.0, 300.0, 80.0),
            scale: 1.0,
        };
        for corner in [FloatingCorner::TopRight, FloatingCorner::BottomLeft] {
            let frame = frame_on(&tiny, SIZE, corner, &[]);
            assert_eq!((frame.width, frame.height), (300.0, 80.0));
            assert_eq!((frame.x, frame.y), (100.0, 100.0));
        }
    }
}
