//! Where the capsule goes: the screen with the focus, the bottom centre of its work area, and
//! the part of the window that takes clicks. Pure geometry in global screen coordinates
//! (`on_top::geometry`).

use crate::on_top::geometry::{Rect, Screen};

/// The window, in logical pixels: room for the capsule's halo around the failure card.
pub(super) const WINDOW: (f64, f64) = (528.0, 320.0);
/// Logical pixels between the window's bottom and the work area's (the capsule's own bottom is
/// another 56 above it, `--capsule-bottom` in `capsule.css`).
pub(super) const BOTTOM_GAP: f64 = 16.0;
/// The failure card inside the window, logical pixels from its top left (`capsule.css`).
const CARD: Rect = Rect {
    x: 64.0,
    y: 56.0,
    width: 400.0,
    height: 208.0,
};

/// Where the window was put, for showing it again and for knowing where the card is.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Placed {
    pub(crate) frame: Rect,
    pub(crate) scale: f64,
}

impl Placed {
    /// The failure card, in global coordinates.
    pub(crate) fn card(&self) -> Rect {
        Rect {
            x: self.frame.x + CARD.x * self.scale,
            y: self.frame.y + CARD.y * self.scale,
            width: CARD.width * self.scale,
            height: CARD.height * self.scale,
        }
    }
}

/// The window at the bottom centre of `screen`'s work area, whole pixels, never outside it.
pub(crate) fn bottom_centre(screen: &Screen) -> Placed {
    let area = screen.work_area;
    let width = (WINDOW.0 * screen.scale).round().min(area.width.max(1.0));
    let height = (WINDOW.1 * screen.scale).round().min(area.height.max(1.0));
    let gap = (BOTTOM_GAP * screen.scale).round();
    let x = (area.x + (area.width - width) / 2.0).round();
    let y = (area.y + area.height - height - gap).round().max(area.y);
    Placed {
        frame: Rect {
            x,
            y,
            width,
            height,
        },
        scale: screen.scale,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::on_top::geometry::Point;
    use crate::on_top::geometry::tests::{mac_screens, rect};

    #[test]
    fn sits_above_the_dock_at_the_bottom_centre_in_points() {
        let screens = mac_screens();
        let placed = bottom_centre(&screens[0]);
        assert_eq!(
            placed.frame,
            rect(492.0, 38.0 + 870.0 - 320.0 - 16.0, 528.0, 320.0)
        );
        let left = bottom_centre(&screens[1]);
        assert_eq!(left.frame.x, -2560.0 + 1016.0);
    }

    #[test]
    fn sizes_by_the_screen_it_lands_on_in_physical_pixels() {
        // Windows: a 150% display to the right of a 100% one, taskbar 72 pixels high.
        let screen = Screen {
            bounds: rect(1920.0, 0.0, 3840.0, 2160.0),
            work_area: rect(1920.0, 0.0, 3840.0, 2088.0),
            scale: 1.5,
        };
        let placed = bottom_centre(&screen);
        assert_eq!(
            placed.frame,
            rect(1920.0 + 1524.0, 2088.0 - 480.0 - 24.0, 792.0, 480.0)
        );
        assert_eq!(
            placed.card(),
            rect(3444.0 + 96.0, 1584.0 + 84.0, 600.0, 312.0)
        );
    }

    #[test]
    fn never_leaves_a_tiny_work_area() {
        let screen = Screen {
            bounds: rect(100.0, 100.0, 300.0, 80.0),
            work_area: rect(100.0, 100.0, 300.0, 80.0),
            scale: 1.0,
        };
        let placed = bottom_centre(&screen);
        assert_eq!(placed.frame, rect(100.0, 100.0, 300.0, 80.0));
    }

    #[test]
    fn the_card_takes_clicks_and_its_halo_does_not() {
        let placed = Placed {
            frame: rect(492.0, 572.0, 528.0, 320.0),
            scale: 1.0,
        };
        let card = placed.card();
        assert!(card.contains(Point {
            x: 492.0 + 70.0,
            y: 572.0 + 60.0
        }));
        assert!(card.contains(Point {
            x: 492.0 + 463.0,
            y: 572.0 + 263.0
        }));
        // The window's see-through margin around the card.
        assert!(!card.contains(Point {
            x: 492.0 + 30.0,
            y: 572.0 + 150.0
        }));
        assert!(!card.contains(Point {
            x: 492.0 + 264.0,
            y: 572.0 + 300.0
        }));
        assert!(!card.contains(Point {
            x: 492.0 + 264.0,
            y: 572.0 + 20.0
        }));
    }
}
