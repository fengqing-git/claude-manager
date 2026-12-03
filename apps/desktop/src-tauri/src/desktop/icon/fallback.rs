//! The icon until Linux sends the app's own (its first install takes minutes): a calm app icon
//! with a white app window on it, the glyph the app shows wherever an account offers its desktop
//! (`AppWindowMac`), clay for Claude Desktop and slate for Google Chrome. Drawn in code, and
//! nothing like Claude's or Google's own mark.

use cm_model::DesktopApp;

use super::canvas::{Canvas, Paint};
use super::layout::{Bounds, Layout};
use super::shape::{RoundedRect, Squircle, blurred_coverage, edge_coverage, stroke_coverage};

/// macOS app icons' corner radius against their body.
const BODY_RADIUS_SHARE: f64 = 0.225;
const CLAY_TOP: Paint = Paint::opaque(0.835, 0.588, 0.478);
const CLAY_BOTTOM: Paint = Paint::opaque(0.718, 0.443, 0.333);
const SLATE_TOP: Paint = Paint::opaque(0.514, 0.580, 0.682);
const SLATE_BOTTOM: Paint = Paint::opaque(0.329, 0.392, 0.490);
/// The window glyph against the body, in the proportions of the app's `AppWindowMac` icon.
const WINDOW_WIDTH_SHARE: f64 = 0.56;
/// The window's centre in the body, up and left of the middle, out of the badge's way.
const WINDOW_CENTER_SHARE: (f64, f64) = (0.46, 0.44);
const WINDOW_ASPECT: f64 = 0.8;
const STROKE_SHARE: f64 = 0.09;
/// Bodies smaller than this draw the window on whole pixels.
const SNAP_BELOW: f64 = 60.0;
const GLYPH: Paint = Paint::white(0.97);

pub(super) fn paint(canvas: &mut Canvas, body: Bounds, layout: Layout, app: DesktopApp) {
    let (top, bottom) = match app {
        DesktopApp::Claude => (CLAY_TOP, CLAY_BOTTOM),
        DesktopApp::Chrome => (SLATE_TOP, SLATE_BOTTOM),
    };
    let side = canvas.side();
    let extent = f64::from(side);
    let shape = Squircle::new(body.left, body.top, body.width(), BODY_RADIUS_SHARE);
    // The Dock's app-icon grid leaves room for the shadow macOS icons carry; Windows icons
    // carry none.
    let shadow = (layout == Layout::Dock && side >= 32)
        .then(|| (shape.shifted(0.0, extent * 0.01), extent * 0.012));
    let window = Window::new(&shape);
    for y in 0..side {
        for x in 0..side {
            let (center_x, center_y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            if let Some((lifted, sigma)) = &shadow {
                let opacity = 0.32 * blurred_coverage(lifted.distance(center_x, center_y), *sigma);
                canvas.blend(x, y, Paint::black(opacity));
            }
            let coverage = shape.coverage(center_x, center_y);
            if coverage <= 0.0 {
                continue;
            }
            let depth = ((center_y - body.top) / body.height()) as f32;
            let colour = top.mix(bottom, depth);
            let face = window.paint(center_x, center_y, colour);
            canvas.blend(x, y, face.scaled(coverage));
        }
    }
}

/// An app window's outline with its three title-bar dots.
struct Window {
    outline: RoundedRect,
    stroke: f64,
    dots: [(f64, f64); 3],
    dot_radius: f64,
    shadow_offset: f64,
    shadow_sigma: f64,
}

impl Window {
    fn new(body: &Squircle) -> Self {
        let size = body.side();
        let width = size * WINDOW_WIDTH_SHARE;
        let height = width * WINDOW_ASPECT;
        let center_x = body.left() + size * WINDOW_CENTER_SHARE.0;
        let center_y = body.top() + size * WINDOW_CENTER_SHARE.1;
        // At taskbar sizes a line between two pixels turns to mush: there the window's edges
        // and its stroke land on whole pixels.
        let is_snapped = size < SNAP_BELOW;
        let snap = |value: f64| if is_snapped { value.round() } else { value };
        let stroke = if is_snapped {
            (width * STROKE_SHARE).round().max(1.0)
        } else {
            width * STROKE_SHARE
        };
        let (left, right) = (snap(center_x - width / 2.0), snap(center_x + width / 2.0));
        let (top, bottom) = (snap(center_y - height / 2.0), snap(center_y + height / 2.0));
        let outline = RoundedRect {
            center_x: (left + right) / 2.0,
            center_y: (top + bottom) / 2.0,
            half_width: (right - left - stroke) / 2.0,
            half_height: (bottom - top - stroke) / 2.0,
            radius: width * 0.12 - stroke / 2.0,
        };
        // Dots sit on pixel centres when snapped, like the stroke's middle.
        let dot = |value: f64| {
            if !is_snapped {
                value
            } else if stroke % 2.0 == 1.0 {
                value.floor() + 0.5
            } else {
                value.round()
            }
        };
        let inner_left = outline.center_x - outline.half_width;
        let dot_y = dot(outline.center_y - outline.half_height * 0.5);
        let spacing = outline.half_width * 0.36;
        Self {
            outline,
            stroke,
            dots: [1.0, 2.0, 3.0].map(|index| (dot(inner_left + spacing * index), dot_y)),
            dot_radius: stroke * 0.62,
            shadow_offset: size * 0.012,
            shadow_sigma: size * 0.014,
        }
    }

    fn coverage(&self, x: f64, y: f64) -> f32 {
        let outline = stroke_coverage(self.outline.distance(x, y), self.stroke);
        // Dots without a clear pixel between them blur into one smudge on the title bar.
        let spacing = self.dots[1].0 - self.dots[0].0;
        if spacing - self.dot_radius * 2.0 < 1.0 {
            return outline;
        }
        self.dots
            .iter()
            .map(|&(dot_x, dot_y)| edge_coverage((x - dot_x).hypot(y - dot_y) - self.dot_radius))
            .fold(outline, f32::max)
    }

    /// The window over `below`, with a faint shadow lifting it off the clay.
    fn paint(&self, x: f64, y: f64, below: Paint) -> Paint {
        let shadow = if self.shadow_sigma >= 1.0 {
            let lifted = self.outline.distance(x, y - self.shadow_offset).abs() - self.stroke / 2.0;
            Paint::black(0.12 * blurred_coverage(lifted, self.shadow_sigma))
        } else {
            Paint::CLEAR
        };
        GLYPH.scaled(self.coverage(x, y)).over(shadow.over(below))
    }
}

#[cfg(test)]
mod tests {
    use super::super::layout::body_bounds;
    use super::*;

    #[test]
    fn draws_a_clay_body_with_a_white_window_and_clear_padding() {
        let mut canvas = Canvas::new(256);
        paint(
            &mut canvas,
            body_bounds(Layout::Dock, 256),
            Layout::Dock,
            DesktopApp::Claude,
        );
        assert_eq!(canvas.get(2, 2).alpha(), 0.0, "the grid's padding is clear");
        let [red, green, blue, alpha] = canvas.get(128, 50).to_rgba8();
        assert!(
            alpha == 255 && red > green && green > blue,
            "clay at the top"
        );
        let window = Window::new(&Squircle::new(25.0, 25.0, 206.0, BODY_RADIUS_SHARE));
        let edge_y = window.outline.center_y + window.outline.half_height;
        let [red, green, blue, _] = canvas.get(128, edge_y as u32).to_rgba8();
        assert!(
            red > 240 && green > 240 && blue > 240,
            "the window's bottom edge"
        );
    }

    #[test]
    fn small_windows_drop_their_dots_but_keep_a_visible_outline() {
        let window = Window::new(&Squircle::new(1.0, 1.0, 14.0, BODY_RADIUS_SHARE));
        assert!(
            window.stroke >= 1.0 && window.stroke.fract() == 0.0,
            "whole pixels"
        );
        let (dot_x, dot_y) = window.dots[1];
        assert!(window.coverage(dot_x, dot_y) < 1e-3, "no dot");
    }
}
