//! Sizes and places of desktop windows on the screen, in logical pixels.

use tauri::Monitor;

use super::MIN_SIDE;
use crate::desktop::engine::Size;

/// The screen's work area in logical pixels; unbounded without a screen.
pub(super) fn area_of(monitor: Option<&Monitor>) -> (f64, f64) {
    monitor.map_or((f64::MAX, f64::MAX), |monitor| {
        let factor = monitor.scale_factor();
        let area = monitor.work_area().size;
        (
            f64::from(area.width) / factor,
            f64::from(area.height) / factor,
        )
    })
}

/// Logical size within the screen's work area.
pub(super) fn fit(monitor: Option<&Monitor>, width: u32, height: u32) -> (f64, f64) {
    let (area_width, area_height) = area_of(monitor);
    let side = |wanted: u32, area: f64| f64::from(wanted).clamp(MIN_SIDE, area.max(MIN_SIDE));
    (side(width, area_width), side(height, area_height))
}

/// A logical size of the native window.
type Extent = (f64, f64);

/// The native window's limits for Linux's: the `strip` added, the minimum within `area`.
pub(super) fn window_limits(
    (area_width, area_height): Extent,
    strip: u32,
    min: Option<Size>,
    max: Option<Size>,
) -> (Option<Extent>, Option<Extent>) {
    let with_strip =
        |(width, height): Size| (f64::from(width), f64::from(height) + f64::from(strip));
    let min = min.map(with_strip).map(|(width, height)| {
        (
            width.min(area_width.max(MIN_SIDE)),
            height.min(area_height.max(MIN_SIDE)),
        )
    });
    let max = max.map(with_strip).map(|(width, height)| match min {
        Some((min_width, min_height)) => (width.max(min_width), height.max(min_height)),
        None => (width, height),
    });
    (min, max)
}

/// The top-left corner of a window of this logical size centred in the screen's work area,
/// in the logical coordinates windows are placed in.
pub(super) fn centered(monitor: &Monitor, width: f64, height: f64) -> (f64, f64) {
    let factor = monitor.scale_factor();
    let area = monitor.work_area();
    let offset = |origin: i32, side: u32, wanted: f64| {
        f64::from(origin) / factor + ((f64::from(side) / factor - wanted) / 2.0).max(0.0)
    };
    (
        offset(area.position.x, area.size.width, width),
        offset(area.position.y, area.size.height, height),
    )
}

#[cfg(test)]
mod tests {
    use super::super::{BAR_HEIGHT, TOP_INSET, inset};
    use super::*;

    #[test]
    fn opens_within_the_screen() {
        assert_eq!(fit(None, 1200, 800), (1200.0, 800.0));
        assert_eq!(fit(None, 0, 10), (MIN_SIDE, MIN_SIDE));
    }

    #[test]
    fn drops_the_strip_in_full_screen_but_for_the_bar() {
        assert_eq!(inset(true, false), 0);
        assert_eq!(inset(false, false), TOP_INSET);
        for is_fullscreen in [true, false] {
            assert_eq!(inset(is_fullscreen, true), BAR_HEIGHT);
        }
    }

    #[test]
    fn keeps_a_minimum_within_the_screen_and_the_maximum_above_it() {
        let area = (1440.0, 875.0);
        for strip in [0, 28, 32] {
            let inset = f64::from(strip);
            let (min, max) = window_limits(area, strip, Some((16_384, 16_384)), Some((300, 200)));
            assert_eq!(min, Some((1440.0, 875.0)));
            assert_eq!(max, Some((1440.0, 875.0)));
            let (min, max) = window_limits(area, strip, Some((400, 300)), Some((800, 600)));
            assert_eq!(min, Some((400.0, 300.0 + inset)));
            assert_eq!(max, Some((800.0, 600.0 + inset)));
            assert_eq!(window_limits(area, strip, None, None), (None, None));
        }
    }
}
