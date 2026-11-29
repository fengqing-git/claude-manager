//! Mouse moves, clicks, drags and wheel scrolling.

use objc2_core_graphics::{CGEventFlags, CGEventType, CGMouseButton};

use super::super::super::{Modifiers, MouseButton, PlatformError, Point, PointerAction};
use super::events::{self, HeldModifiers, Poster};

/// Most clicks in one burst; four already selects a paragraph in most apps.
const MAX_CLICKS: u32 = 10;
/// One drag step every this many milliseconds, about a 120 Hz mouse.
const DRAG_STEP_MS: u32 = 8;
const MAX_DRAG_STEPS: usize = 2000;
const MAX_DRAG_MS: u32 = 60_000;
/// Notches per axis in one scroll.
const MAX_SCROLL_LINES: i32 = 1000;

struct ButtonEvents {
    down: CGEventType,
    up: CGEventType,
    dragged: CGEventType,
    button: CGMouseButton,
}

fn button_events(button: MouseButton) -> ButtonEvents {
    match button {
        MouseButton::Left => ButtonEvents {
            down: CGEventType::LeftMouseDown,
            up: CGEventType::LeftMouseUp,
            dragged: CGEventType::LeftMouseDragged,
            button: CGMouseButton::Left,
        },
        MouseButton::Right => ButtonEvents {
            down: CGEventType::RightMouseDown,
            up: CGEventType::RightMouseUp,
            dragged: CGEventType::RightMouseDragged,
            button: CGMouseButton::Right,
        },
        MouseButton::Middle => ButtonEvents {
            down: CGEventType::OtherMouseDown,
            up: CGEventType::OtherMouseUp,
            dragged: CGEventType::OtherMouseDragged,
            button: CGMouseButton::Center,
        },
    }
}

pub(super) fn perform(poster: &Poster, action: &PointerAction) -> Result<(), PlatformError> {
    match action {
        PointerAction::Move { to } => move_to(poster, checked(*to)?, CGEventFlags::empty()),
        PointerAction::Click {
            at,
            button,
            count,
            modifiers,
        } => click(poster, checked(*at)?, *button, *count, *modifiers),
        PointerAction::Drag {
            path,
            button,
            duration_ms,
            modifiers,
        } => {
            let path = path
                .iter()
                .map(|point| checked(*point))
                .collect::<Result<Vec<_>, _>>()?;
            drag(poster, &path, *button, *duration_ms, *modifiers)
        }
        PointerAction::Scroll { at, dx, dy } => scroll(poster, checked(*at)?, *dx, *dy),
    }
}

fn checked(point: Point) -> Result<Point, PlatformError> {
    if point.x.is_finite() && point.y.is_finite() {
        Ok(point)
    } else {
        Err(PlatformError::Failed(
            "the position is not a number".to_owned(),
        ))
    }
}

fn move_to(poster: &Poster, to: Point, flags: CGEventFlags) -> Result<(), PlatformError> {
    poster.mouse(CGEventType::MouseMoved, to, CGMouseButton::Left, flags, 0)?;
    // Hover effects and tracking areas update before the next event arrives.
    events::pause(15);
    Ok(())
}

fn click(
    poster: &Poster,
    at: Point,
    button: MouseButton,
    count: u32,
    modifiers: Modifiers,
) -> Result<(), PlatformError> {
    let events = button_events(button);
    let flags = events::modifier_flags(modifiers);
    let held = HeldModifiers::press(poster, modifiers)?;
    move_to(poster, at, flags)?;
    // Each press carries its place in the burst, which is how apps tell a double click
    // from two single ones.
    for click_state in 1..=count.clamp(1, MAX_CLICKS) {
        let click_state = i64::from(click_state);
        poster.mouse(events.down, at, events.button, flags, click_state)?;
        events::pause(10);
        poster.mouse(events.up, at, events.button, flags, click_state)?;
        if click_state < i64::from(count) {
            events::pause(30);
        }
    }
    held.release()
}

fn drag(
    poster: &Poster,
    path: &[Point],
    button: MouseButton,
    duration_ms: u32,
    modifiers: Modifiers,
) -> Result<(), PlatformError> {
    let (Some(&start), Some(&end)) = (path.first(), path.last()) else {
        return Err(PlatformError::Failed(
            "a drag needs at least one point".to_owned(),
        ));
    };
    let duration_ms = duration_ms.min(MAX_DRAG_MS);
    let steps = (duration_ms / DRAG_STEP_MS) as usize;
    let points = drag_points(path, steps);
    let pause_ms = if points.is_empty() {
        0
    } else {
        u64::from(duration_ms) / points.len() as u64
    };
    let events = button_events(button);
    let flags = events::modifier_flags(modifiers);
    let held = HeldModifiers::press(poster, modifiers)?;
    move_to(poster, start, flags)?;
    poster.mouse(events.down, start, events.button, flags, 1)?;
    // Apps start a drag only after seeing the press on its own.
    events::pause(30);
    for point in points {
        poster.mouse(events.dragged, point, events.button, flags, 1)?;
        events::pause(pause_ms);
    }
    // Drop targets often need a moment of hovering before they accept.
    events::pause(30);
    poster.mouse(events.up, end, events.button, flags, 1)?;
    held.release()
}

/// The points a drag passes after its start, at least one per segment and about `steps` in
/// all, spread by length so the speed is even. Every corner of the path is included.
pub(super) fn drag_points(path: &[Point], steps: usize) -> Vec<Point> {
    let segments: Vec<(Point, Point, f64)> = path
        .windows(2)
        .map(|pair| {
            let (from, to) = (pair[0], pair[1]);
            (from, to, (to.x - from.x).hypot(to.y - from.y))
        })
        .collect();
    if segments.is_empty() {
        return Vec::new();
    }
    let steps = steps.clamp(segments.len(), MAX_DRAG_STEPS.max(segments.len()));
    let total: f64 = segments.iter().map(|segment| segment.2).sum();
    let mut points = Vec::with_capacity(steps);
    for (from, to, length) in segments {
        let share = if total > 0.0 {
            (steps as f64 * length / total).round() as usize
        } else {
            steps / path.len().saturating_sub(1).max(1)
        };
        let count = share.max(1);
        points.extend((1..=count).map(|index| {
            let fraction = index as f64 / count as f64;
            Point {
                x: from.x + (to.x - from.x) * fraction,
                y: from.y + (to.y - from.y) * fraction,
            }
        }));
    }
    points
}

fn scroll(poster: &Poster, at: Point, dx: i32, dy: i32) -> Result<(), PlatformError> {
    move_to(poster, at, CGEventFlags::empty())?;
    for (vertical, horizontal) in scroll_steps(dx, dy) {
        // A wheel's positive values move content up and left; ours scroll down and right.
        poster.scroll(at, -vertical, -horizontal)?;
        events::pause(5);
    }
    Ok(())
}

/// One wheel notch per event on each axis, both axes advancing together.
pub(super) fn scroll_steps(dx: i32, dy: i32) -> Vec<(i32, i32)> {
    let dx = dx.clamp(-MAX_SCROLL_LINES, MAX_SCROLL_LINES);
    let dy = dy.clamp(-MAX_SCROLL_LINES, MAX_SCROLL_LINES);
    let count = dx.unsigned_abs().max(dy.unsigned_abs());
    (0..count)
        .map(|index| {
            let vertical = if index < dy.unsigned_abs() {
                dy.signum()
            } else {
                0
            };
            let horizontal = if index < dx.unsigned_abs() {
                dx.signum()
            } else {
                0
            };
            (vertical, horizontal)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: f64, y: f64) -> Point {
        Point { x, y }
    }

    #[test]
    fn spreads_drag_steps_evenly_along_a_line() {
        let points = drag_points(&[point(0.0, 0.0), point(100.0, 0.0)], 4);
        assert_eq!(
            points,
            [
                point(25.0, 0.0),
                point(50.0, 0.0),
                point(75.0, 0.0),
                point(100.0, 0.0)
            ]
        );
    }

    #[test]
    fn passes_every_corner_of_a_path() {
        let square = [point(0.0, 0.0), point(10.0, 0.0), point(10.0, 10.0)];
        assert_eq!(
            drag_points(&square, 0),
            [point(10.0, 0.0), point(10.0, 10.0)]
        );
        let path = [point(0.0, 0.0), point(30.0, 0.0), point(30.0, 10.0)];
        let points = drag_points(&path, 8);
        assert_eq!(points.len(), 8);
        assert!(points.contains(&point(30.0, 0.0)));
        assert_eq!(points.last(), Some(&point(30.0, 10.0)));
    }

    #[test]
    fn a_single_point_drag_has_no_motion() {
        assert!(drag_points(&[point(5.0, 5.0)], 10).is_empty());
    }

    #[test]
    fn scrolls_one_notch_per_event_on_both_axes() {
        assert_eq!(scroll_steps(0, 3), [(1, 0), (1, 0), (1, 0)]);
        assert_eq!(scroll_steps(-2, 1), [(1, -1), (0, -1)]);
        assert!(scroll_steps(0, 0).is_empty());
        assert_eq!(scroll_steps(0, i32::MIN).len(), MAX_SCROLL_LINES as usize);
    }
}
