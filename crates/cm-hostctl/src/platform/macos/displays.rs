//! Displays in the global coordinate space, and which one covers a given area.

#![allow(unsafe_code)]

use objc2_core_graphics::{
    CGDirectDisplayID, CGDisplayBounds, CGDisplayCopyDisplayMode, CGDisplayMode, CGError,
    CGGetActiveDisplayList, CGMainDisplayID,
};

use super::super::{Display, PlatformError, Rect};
use super::cf_values;

/// More displays than any Mac drives at once.
const MAX_DISPLAYS: usize = 32;

/// Active displays, the main one first.
pub(super) fn list() -> Result<Vec<Display>, PlatformError> {
    let mut ids: [CGDirectDisplayID; MAX_DISPLAYS] = [0; MAX_DISPLAYS];
    let mut count = 0_u32;
    // SAFETY: `ids` has room for MAX_DISPLAYS entries, the most the call is told to write,
    // and `count` is a valid out-pointer.
    let result =
        unsafe { CGGetActiveDisplayList(MAX_DISPLAYS as u32, ids.as_mut_ptr(), &mut count) };
    if result != CGError::Success {
        return Err(PlatformError::Failed(format!(
            "could not list the displays (CoreGraphics error {})",
            result.0
        )));
    }
    let main = CGMainDisplayID();
    let mut displays: Vec<Display> = ids
        .iter()
        .take(count as usize)
        .map(|&id| Display {
            id,
            bounds: cf_values::rect(CGDisplayBounds(id)),
            scale: scale(id),
            is_main: id == main,
        })
        .collect();
    displays.sort_by_key(|display| !display.is_main);
    Ok(displays)
}

/// Backing pixels per point: the current mode's pixel width over its point width.
fn scale(id: CGDirectDisplayID) -> f64 {
    let Some(mode) = CGDisplayCopyDisplayMode(id) else {
        return 1.0;
    };
    let points = CGDisplayMode::width(Some(&mode));
    let pixels = CGDisplayMode::pixel_width(Some(&mode));
    if points == 0 || pixels == 0 {
        return 1.0;
    }
    pixels as f64 / points as f64
}

/// The part of the global space both rectangles cover.
pub(super) fn intersection(a: Rect, b: Rect) -> Option<Rect> {
    let left = a.x.max(b.x);
    let top = a.y.max(b.y);
    let right = (a.x + a.width).min(b.x + b.width);
    let bottom = (a.y + a.height).min(b.y + b.height);
    (right > left && bottom > top).then_some(Rect {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    })
}

/// The display showing most of `area`, if any shows part of it.
pub(super) fn covering(displays: &[Display], area: Rect) -> Option<(&Display, Rect)> {
    displays
        .iter()
        .filter_map(|display| intersection(display.bounds, area).map(|part| (display, part)))
        .max_by(|(_, a), (_, b)| (a.width * a.height).total_cmp(&(b.width * b.height)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    fn display(id: u32, bounds: Rect) -> Display {
        Display {
            id,
            bounds,
            scale: 2.0,
            is_main: id == 1,
        }
    }

    #[test]
    fn intersects_overlapping_rectangles_only() {
        assert_eq!(
            intersection(rect(0.0, 0.0, 100.0, 100.0), rect(50.0, -20.0, 100.0, 50.0)),
            Some(rect(50.0, 0.0, 50.0, 30.0))
        );
        assert_eq!(
            intersection(rect(0.0, 0.0, 10.0, 10.0), rect(10.0, 0.0, 10.0, 10.0)),
            None
        );
    }

    #[test]
    fn picks_the_display_showing_most_of_an_area() {
        let displays = [
            display(1, rect(0.0, 0.0, 1512.0, 982.0)),
            display(2, rect(-1920.0, -200.0, 1920.0, 1080.0)),
        ];
        let (chosen, part) = covering(&displays, rect(-300.0, 100.0, 400.0, 100.0)).unwrap();
        assert_eq!(chosen.id, 2);
        assert_eq!(part, rect(-300.0, 100.0, 300.0, 100.0));
        assert!(covering(&displays, rect(5000.0, 0.0, 10.0, 10.0)).is_none());
    }
}
