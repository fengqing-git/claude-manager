//! Where things go: how the base fills the canvas on each system, and where the badge sits on
//! the base's visible part.

use image::RgbaImage;

use super::canvas::{Canvas, Region};

/// The macOS app-icon grid: an 824-point body centred on a 1024-point canvas.
const DOCK_BODY_SHARE: f64 = 824.0 / 1024.0;
/// Windows icons fill their square; the margin left around the body on the taskbar.
const TASKBAR_MARGIN_SHARE: f64 = 0.045;
/// Below this side every pixel counts: a one-pixel margin, a larger badge, no shadow.
const SMALL_SIDE: u32 = 48;
/// The badge's side against the canvas: as the avatar beside the name, readable in the Dock.
const BADGE_SHARE: f64 = 0.42;
/// At 16 pixels the badge takes a larger share, so its colour still reads.
const SMALL_BADGE_SHARE: f64 = 0.5;
/// How far past the body's corner the badge reaches, like a macOS badge.
const OVERHANG_SHARE: f64 = 0.035;
/// The clear gap that cuts the badge out of the icon.
const GAP_SHARE: f64 = 0.018;
/// What the badge keeps from the canvas edge, so it never looks clipped.
const EDGE_SHARE: f64 = 0.02;
/// A badge smaller than this shows its colour alone: an initial would be a smudge.
const MIN_MARK_SIDE: u32 = 16;

/// Which system shows the icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Layout {
    /// The macOS app-icon grid: the guest icon's own padding and shadow stay as drawn.
    Dock,
    /// The macOS padding trimmed, so the icon is as large as its neighbours on the taskbar.
    Taskbar,
}

impl Layout {
    pub(super) fn native() -> Self {
        if cfg!(windows) {
            Self::Taskbar
        } else {
            Self::Dock
        }
    }
}

/// A box in canvas pixels, by its edges.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Bounds {
    pub(super) left: f64,
    pub(super) top: f64,
    pub(super) right: f64,
    pub(super) bottom: f64,
}

impl Bounds {
    pub(super) fn width(&self) -> f64 {
        self.right - self.left
    }

    pub(super) fn height(&self) -> f64 {
        self.bottom - self.top
    }

    fn center_x(&self) -> f64 {
        (self.left + self.right) / 2.0
    }

    fn center_y(&self) -> f64 {
        (self.top + self.bottom) / 2.0
    }
}

/// Where an icon's body goes on a canvas of `side` pixels.
pub(super) fn body_bounds(layout: Layout, side: u32) -> Bounds {
    let extent = f64::from(side);
    let margin = match layout {
        Layout::Dock => extent * (1.0 - DOCK_BODY_SHARE) / 2.0,
        Layout::Taskbar if side < SMALL_SIDE => 1.0_f64.min(extent / 8.0),
        Layout::Taskbar => (extent * TASKBAR_MARGIN_SHARE).round(),
    };
    Bounds {
        left: margin,
        top: margin,
        right: extent - margin,
        bottom: extent - margin,
    }
}

/// The opaque part of a picture (alpha at least one half): an icon's body without its shadow.
fn visible_bounds(width: u32, height: u32, alpha: impl Fn(u32, u32) -> f32) -> Option<Bounds> {
    let mut found: Option<(u32, u32, u32, u32)> = None;
    for y in 0..height {
        for x in 0..width {
            if alpha(x, y) >= 0.5 {
                let (left, top, right, bottom) = found.unwrap_or((x, y, x, y));
                found = Some((left.min(x), top.min(y), right.max(x), bottom.max(y)));
            }
        }
    }
    found.map(|(left, top, right, bottom)| Bounds {
        left: f64::from(left),
        top: f64::from(top),
        right: f64::from(right) + 1.0,
        bottom: f64::from(bottom) + 1.0,
    })
}

pub(super) fn canvas_body(canvas: &Canvas) -> Option<Bounds> {
    visible_bounds(canvas.side(), canvas.side(), |x, y| {
        canvas.get(x, y).alpha()
    })
}

/// The square of the guest icon to stretch over the canvas, so its body lands where the
/// layout puts bodies.
pub(super) fn base_region(base: &RgbaImage, layout: Layout, side: u32) -> Region {
    if layout == Layout::Dock {
        return Region::whole(base);
    }
    fitted_region(base, layout, side)
}

/// The square whose stretch puts the icon's visible part where the layout puts bodies: the
/// taskbar's way with a macOS icon, and the Dock's with Google Chrome's logo, which has none of
/// the macOS padding and would otherwise look larger than its neighbours.
pub(super) fn fitted_region(base: &RgbaImage, layout: Layout, side: u32) -> Region {
    let alpha = |x, y| f32::from(base.get_pixel(x, y).0[3]) / 255.0;
    let Some(body) = visible_bounds(base.width(), base.height(), alpha) else {
        return Region::whole(base);
    };
    let target = body_bounds(layout, side);
    let source_per_pixel = body.width().max(body.height()) / target.width();
    let region_side = (f64::from(side) * source_per_pixel).round().max(1.0);
    Region {
        left: (body.center_x() - region_side / 2.0).round() as i64,
        top: (body.center_y() - region_side / 2.0).round() as i64,
        side: region_side as u32,
    }
}

/// Where the badge goes and how it is set apart, in whole pixels so its edges stay crisp.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct BadgePlacement {
    pub(super) left: u32,
    pub(super) top: u32,
    pub(super) side: u32,
    pub(super) gap: f64,
    pub(super) shadow: Option<Shadow>,
    /// Whether the badge is large enough for an initial or a picture.
    pub(super) shows_mark: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Shadow {
    pub(super) offset_y: f64,
    pub(super) sigma: f64,
    pub(super) opacity: f32,
}

impl Shadow {
    fn reach(&self) -> f64 {
        self.offset_y + self.sigma * 2.5
    }
}

/// The badge at the bottom right of the icon's visible `body`, always inside the canvas.
pub(super) fn badge_placement(body: Bounds, side: u32) -> BadgePlacement {
    let extent = f64::from(side);
    let smallness = (f64::from(SMALL_SIDE.saturating_sub(side)) / 32.0).clamp(0.0, 1.0);
    let share = BADGE_SHARE + (SMALL_BADGE_SHARE - BADGE_SHARE) * smallness;
    let badge = (extent * share).round().clamp(1.0, extent);
    let shadow = (side >= SMALL_SIDE).then_some(Shadow {
        offset_y: extent * 0.008,
        sigma: extent * 0.012,
        opacity: 0.3,
    });
    let reach = shadow
        .map_or(0.0, |shadow| shadow.reach())
        .max((extent * EDGE_SHARE).max(1.0))
        .ceil();
    let overhang = (extent * OVERHANG_SHARE).round();
    let right = (body.right + overhang).min(extent - reach).round();
    let bottom = (body.bottom + overhang).min(extent - reach).round();
    let left = (right - badge).max(0.0);
    let top = (bottom - badge).max(0.0);
    let side_pixels = badge as u32;
    BadgePlacement {
        left: left as u32,
        top: top as u32,
        side: side_pixels,
        gap: (extent * GAP_SHARE).max(1.0),
        shadow,
        shows_mark: side_pixels >= MIN_MARK_SIDE,
    }
}

#[cfg(test)]
mod tests {
    use super::super::test_support;
    use super::*;

    #[test]
    fn dock_bodies_follow_the_macos_icon_grid() {
        let body = body_bounds(Layout::Dock, 1024);
        assert_eq!((body.left, body.right), (100.0, 924.0));
    }

    #[test]
    fn finds_the_body_without_its_shadow() {
        let icon = test_support::guest_icon(256);
        let alpha = |x, y| f32::from(icon.get_pixel(x, y).0[3]) / 255.0;
        let body = visible_bounds(256, 256, alpha).unwrap();
        let expected = body_bounds(Layout::Dock, 256);
        assert!((body.left - expected.left).abs() <= 1.0, "{body:?}");
        assert!((body.bottom - expected.bottom).abs() <= 1.0, "{body:?}");
    }

    #[test]
    fn taskbar_trims_the_macos_padding() {
        let icon = test_support::guest_icon(256);
        let region = base_region(&icon, Layout::Taskbar, 32);
        assert!(region.side < 230 && region.left > 0, "{region:?}");
        assert_eq!(base_region(&icon, Layout::Dock, 32), Region::whole(&icon));
    }

    #[test]
    fn badge_overhangs_the_body_but_stays_on_the_canvas() {
        for side in [16, 20, 24, 32, 40, 48, 64, 128, 256, 512] {
            for layout in [Layout::Dock, Layout::Taskbar] {
                let body = body_bounds(layout, side);
                let badge = badge_placement(body, side);
                let right = f64::from(badge.left + badge.side);
                let bottom = f64::from(badge.top + badge.side);
                assert!(right < f64::from(side) && bottom < f64::from(side));
                assert!(right >= body.right - 0.5, "{side} {layout:?}: {badge:?}");
                assert_eq!(badge.shows_mark, badge.side >= MIN_MARK_SIDE);
            }
        }
        let large = badge_placement(body_bounds(Layout::Dock, 256), 256);
        assert!(f64::from(large.left + large.side) > body_bounds(Layout::Dock, 256).right);
        assert!((100..=112).contains(&large.side), "{large:?}");
        let small = badge_placement(body_bounds(Layout::Taskbar, 16), 16);
        assert!(!small.shows_mark && small.side == 8 && small.shadow.is_none());
    }
}
