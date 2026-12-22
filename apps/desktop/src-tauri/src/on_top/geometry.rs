//! Screens and windows in the platform's global coordinates, y downwards: points from the main
//! display's top left on macOS (Quartz), physical pixels of the virtual screen on Windows.

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Point {
    pub(crate) x: f64,
    pub(crate) y: f64,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Rect {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl Rect {
    pub(crate) fn centre(&self) -> Point {
        Point {
            x: self.x + self.width / 2.0,
            y: self.y + self.height / 2.0,
        }
    }

    /// Half-open, as screens tile: a point on the edge between two belongs to one.
    pub(crate) fn contains(&self, point: Point) -> bool {
        point.x >= self.x
            && point.x < self.x + self.width
            && point.y >= self.y
            && point.y < self.y + self.height
    }

    /// The part of it inside `area`, which it reaches into.
    pub(crate) fn within(&self, area: Rect) -> Rect {
        let (x, y) = (self.x.max(area.x), self.y.max(area.y));
        Rect {
            x,
            y,
            width: (self.x + self.width).min(area.x + area.width) - x,
            height: (self.y + self.height).min(area.y + area.height) - y,
        }
    }

    pub(crate) fn distance_to(&self, point: Point) -> f64 {
        let dx = (self.x - point.x)
            .max(point.x - self.x - self.width)
            .max(0.0);
        let dy = (self.y - point.y)
            .max(point.y - self.y - self.height)
            .max(0.0);
        dx.hypot(dy)
    }
}

/// How far a window reaches beyond its page on each side. On Windows one without a title bar
/// that has a shadow keeps the system's border there, which nobody sees
/// (tao's `calculate_insets_for_dpi`).
#[cfg(any(windows, test))]
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Border {
    left: f64,
    top: f64,
    right: f64,
    bottom: f64,
}

#[cfg(any(windows, test))]
impl Border {
    pub(crate) fn between(window: Rect, page: Rect) -> Self {
        Self {
            left: page.x - window.x,
            top: page.y - window.y,
            right: window.x + window.width - page.x - page.width,
            bottom: window.y + window.height - page.y - page.height,
        }
    }

    /// The window around a page at `page`.
    pub(crate) fn around(self, page: Rect) -> Rect {
        Rect {
            x: page.x - self.left,
            y: page.y - self.top,
            width: page.width + self.left + self.right,
            height: page.height + self.top + self.bottom,
        }
    }
}

/// A display: its bounds and work area (without the menu bar, Dock or taskbar), and how many
/// global units one logical pixel takes on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Screen {
    pub(crate) bounds: Rect,
    pub(crate) work_area: Rect,
    pub(crate) scale: f64,
}

/// A monitor as Tauri gives it, in physical pixels, as a screen in global units. On macOS a
/// monitor's "physical" pixels are its points times its own scale, so dividing by that scale
/// gives Quartz points back, where one logical pixel is one point.
pub(crate) fn screen(bounds: Rect, work_area: Rect, scale: f64, is_in_points: bool) -> Screen {
    let units = if is_in_points && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let convert = |rect: Rect| Rect {
        x: rect.x / units,
        y: rect.y / units,
        width: rect.width / units,
        height: rect.height / units,
    };
    Screen {
        bounds: convert(bounds),
        work_area: convert(work_area),
        scale: if is_in_points { 1.0 } else { scale },
    }
}

/// The screen holding `point`, else the nearest one.
pub(crate) fn pick(screens: &[Screen], point: Point) -> Option<&Screen> {
    screens
        .iter()
        .find(|screen| screen.bounds.contains(point))
        .or_else(|| {
            screens.iter().min_by(|a, b| {
                a.bounds
                    .distance_to(point)
                    .total_cmp(&b.bounds.distance_to(point))
            })
        })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn rect(x: f64, y: f64, width: f64, height: f64) -> Rect {
        Rect {
            x,
            y,
            width,
            height,
        }
    }

    /// A 1512×982 point MacBook with a 2560×1440 display to its left, tops aligned.
    pub(crate) fn mac_screens() -> Vec<Screen> {
        vec![
            Screen {
                bounds: rect(0.0, 0.0, 1512.0, 982.0),
                work_area: rect(0.0, 38.0, 1512.0, 870.0),
                scale: 1.0,
            },
            Screen {
                bounds: rect(-2560.0, 0.0, 2560.0, 1440.0),
                work_area: rect(-2560.0, 25.0, 2560.0, 1415.0),
                scale: 1.0,
            },
        ]
    }

    #[test]
    fn reads_mac_monitors_back_in_points_and_windows_ones_in_pixels() {
        // A Retina display left of the main one: Tauri scales each by its own factor.
        let retina = screen(
            rect(-5120.0, 0.0, 5120.0, 2880.0),
            rect(-5120.0, 50.0, 5120.0, 2830.0),
            2.0,
            true,
        );
        assert_eq!(retina.bounds, rect(-2560.0, 0.0, 2560.0, 1440.0));
        assert_eq!(retina.work_area, rect(-2560.0, 25.0, 2560.0, 1415.0));
        assert_eq!(retina.scale, 1.0);
        let windows = screen(
            rect(1920.0, 0.0, 3840.0, 2160.0),
            rect(1920.0, 0.0, 3840.0, 2088.0),
            1.5,
            false,
        );
        assert_eq!(windows.bounds, rect(1920.0, 0.0, 3840.0, 2160.0));
        assert_eq!(windows.scale, 1.5);
    }

    #[test]
    fn picks_the_screen_holding_the_focused_window() {
        let screens = mac_screens();
        let left = pick(
            &screens,
            Point {
                x: -900.0,
                y: 700.0,
            },
        )
        .unwrap();
        assert_eq!(left.bounds.x, -2560.0);
        let main = pick(&screens, Point { x: 10.0, y: 10.0 }).unwrap();
        assert_eq!(main.bounds.x, 0.0);
        // On the shared edge, the screen it starts.
        let edge = pick(&screens, Point { x: 0.0, y: 500.0 }).unwrap();
        assert_eq!(edge.bounds.x, 0.0);
    }

    #[test]
    fn a_page_keeps_its_place_and_size_within_whatever_border_its_window_has() {
        let page = rect(1524.0, 792.0, 380.0, 232.0);
        // Windows 11 at 100 %, as tao lays out a window with a shadow and no title bar.
        let border = Border::between(
            rect(100.0, 100.0, 816.0, 609.0),
            rect(108.0, 101.0, 800.0, 600.0),
        );
        let window = border.around(page);
        assert_eq!(window, rect(1516.0, 791.0, 396.0, 241.0));
        assert_eq!(Border::between(window, page), border);
        // One without a shadow is all page.
        assert_eq!(Border::between(page, page).around(page), page);
        assert_eq!(Border::default().around(page), page);
    }

    #[test]
    fn takes_the_nearest_screen_for_a_point_off_every_screen() {
        let screens = mac_screens();
        // Below the MacBook, where the taller display does not reach.
        let near = pick(
            &screens,
            Point {
                x: 700.0,
                y: 1300.0,
            },
        )
        .unwrap();
        assert_eq!(near.bounds.x, 0.0);
        let far_left = pick(
            &screens,
            Point {
                x: -4000.0,
                y: 300.0,
            },
        )
        .unwrap();
        assert_eq!(far_left.bounds.x, -2560.0);
        assert!(pick(&[], Point { x: 0.0, y: 0.0 }).is_none());
    }
}
