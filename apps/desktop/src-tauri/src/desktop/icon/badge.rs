//! The badge that tells accounts apart: the account's avatar (its picture, or its initial on its
//! colour) cut out of the icon's corner by a clear gap, with a soft shadow under it, so it reads
//! on the icon and on light and dark Docks and taskbars alike.

use cm_model::Color;
use image::RgbaImage;

use super::canvas::{Canvas, Paint, resample};
use super::colors::badge_fill;
use super::glyph::{self, Glyph};
use super::layout::{BadgePlacement, Shadow};
use super::picture::cover_region;
use super::shape::{Squircle, blurred_coverage, edge_coverage};

/// The avatar's corner radius against its side.
const RADIUS_SHARE: f64 = 0.28;
/// The avatar's sheen: white at this opacity at the top, gone this far down.
const SHEEN_OPACITY: f32 = 0.16;
const SHEEN_REACH: f32 = 0.6;
/// The avatar's inner hairline, on its colour and on a picture.
const HAIRLINE_ON_COLOUR: f32 = 0.08;
const HAIRLINE_ON_PICTURE: f32 = 0.14;
/// What shows through a picture's clear pixels.
const PICTURE_BACKDROP: Paint = Paint::opaque(0.95, 0.95, 0.96);

/// An account's look, decoded once for every size drawn from it.
pub(super) struct BadgeLook {
    pub(super) initial: String,
    pub(super) color: Color,
    pub(super) picture: Option<RgbaImage>,
}

pub(super) fn paint(canvas: &mut Canvas, placement: &BadgePlacement, look: &BadgeLook) {
    let side = f64::from(placement.side);
    let shape = Squircle::new(
        f64::from(placement.left),
        f64::from(placement.top),
        side,
        RADIUS_SHARE,
    );
    cut_gap(canvas, &shape, placement.gap);
    if let Some(shadow) = placement.shadow {
        cast_shadow(canvas, &shape, shadow);
    }
    let face = Face::new(look, placement);
    let hairline = (side * 0.008).max(0.75);
    let hairline_opacity = match face {
        Face::Picture(_) => HAIRLINE_ON_PICTURE,
        Face::Colour { .. } if placement.shows_mark => HAIRLINE_ON_COLOUR,
        Face::Colour { .. } => 0.0,
    };
    for y in 0..placement.side {
        for x in 0..placement.side {
            let (canvas_x, canvas_y) = (placement.left + x, placement.top + y);
            let distance = shape.distance(f64::from(canvas_x) + 0.5, f64::from(canvas_y) + 0.5);
            let coverage = edge_coverage(distance);
            if coverage <= 0.0 {
                continue;
            }
            let ring = (coverage - edge_coverage(distance + hairline)) / coverage;
            let content =
                Paint::black(hairline_opacity * ring).over(face.get(x, y, placement.side));
            canvas.blend(canvas_x, canvas_y, content.scaled(coverage));
        }
    }
}

/// Clears a ring around the badge, so the Dock or taskbar shows between badge and icon.
fn cut_gap(canvas: &mut Canvas, shape: &Squircle, gap: f64) {
    let hole = shape.grown(gap);
    for (x, y) in pixels_near(canvas.side(), &hole, 1.0) {
        let coverage = hole.coverage(f64::from(x) + 0.5, f64::from(y) + 0.5);
        canvas.fade(x, y, 1.0 - coverage);
    }
}

fn cast_shadow(canvas: &mut Canvas, shape: &Squircle, shadow: Shadow) {
    let lifted = shape.shifted(0.0, shadow.offset_y);
    for (x, y) in pixels_near(canvas.side(), &lifted, shadow.sigma * 3.0) {
        let distance = lifted.distance(f64::from(x) + 0.5, f64::from(y) + 0.5);
        let opacity = shadow.opacity * blurred_coverage(distance, shadow.sigma);
        canvas.blend(x, y, Paint::black(opacity));
    }
}

/// The canvas pixels within `margin` of the shape's square.
fn pixels_near(side: u32, shape: &Squircle, margin: f64) -> impl Iterator<Item = (u32, u32)> {
    let clamp = |value: f64| value.clamp(0.0, f64::from(side)) as u32;
    let left = clamp((shape.left() - margin).floor());
    let top = clamp((shape.top() - margin).floor());
    let right = clamp((shape.left() + shape.side() + margin).ceil());
    let bottom = clamp((shape.top() + shape.side() + margin).ceil());
    (top..bottom).flat_map(move |y| (left..right).map(move |x| (x, y)))
}

/// What the badge shows inside its outline.
enum Face {
    Picture(Vec<Paint>),
    Colour { fill: Paint, glyph: Option<Glyph> },
}

impl Face {
    fn new(look: &BadgeLook, placement: &BadgePlacement) -> Self {
        let side = placement.side;
        if placement.shows_mark
            && let Some(picture) = &look.picture
        {
            return Self::Picture(resample(picture, cover_region(picture), side));
        }
        let glyph = placement
            .shows_mark
            .then(|| glyph::render(&look.initial, side))
            .flatten();
        Self::Colour {
            fill: badge_fill(look.color),
            glyph,
        }
    }

    fn get(&self, x: u32, y: u32, side: u32) -> Paint {
        match self {
            Self::Picture(pixels) => pixels
                .get(y as usize * side as usize + x as usize)
                .copied()
                .unwrap_or(Paint::CLEAR)
                .over(PICTURE_BACKDROP),
            Self::Colour { fill, glyph } => {
                let face = with_sheen(*fill, y, side);
                match glyph {
                    Some(glyph) => glyph.get(x, y).over(face),
                    None => face,
                }
            }
        }
    }
}

/// The avatar's colour at row `y` of a badge `side` pixels tall, its sheen included.
pub(super) fn with_sheen(fill: Paint, y: u32, side: u32) -> Paint {
    let depth = (y as f32 + 0.5) / side.max(1) as f32;
    let sheen = SHEEN_OPACITY * (1.0 - depth / SHEEN_REACH).max(0.0);
    Paint::white(sheen).over(fill)
}

#[cfg(test)]
mod tests {
    use super::super::layout::{Bounds, badge_placement};
    use super::*;

    fn look(picture: Option<RgbaImage>) -> BadgeLook {
        BadgeLook {
            initial: "W".to_owned(),
            color: Color::Teal,
            picture,
        }
    }

    fn opaque_canvas(side: u32) -> Canvas {
        let mut canvas = Canvas::new(side);
        for y in 0..side {
            for x in 0..side {
                canvas.blend(x, y, Paint::opaque(0.85, 0.47, 0.34));
            }
        }
        canvas
    }

    fn full_body(side: u32) -> Bounds {
        let extent = f64::from(side);
        Bounds {
            left: 0.0,
            top: 0.0,
            right: extent,
            bottom: extent,
        }
    }

    #[test]
    fn cuts_a_clear_gap_between_badge_and_icon() {
        let mut canvas = opaque_canvas(128);
        let placement = badge_placement(full_body(128), 128);
        paint(&mut canvas, &placement, &look(None));
        let gap_x = placement.left - 1 - (placement.gap / 2.0) as u32;
        let middle = placement.top + placement.side / 2;
        assert!(
            canvas.get(gap_x, middle).alpha() < 0.35,
            "the gap shows through"
        );
        assert_eq!(
            canvas.get(4, 4).to_rgba8()[3],
            255,
            "the icon stays elsewhere"
        );
    }

    #[test]
    fn a_picture_fills_the_badge_in_place_of_the_colour() {
        let picture = RgbaImage::from_pixel(64, 48, image::Rgba([250, 20, 200, 255]));
        let mut canvas = opaque_canvas(128);
        let placement = badge_placement(full_body(128), 128);
        paint(&mut canvas, &placement, &look(Some(picture)));
        let middle = canvas.get(
            placement.left + placement.side / 2,
            placement.top + placement.side / 2,
        );
        assert_eq!(middle.to_rgba8(), [250, 20, 200, 255]);
    }
}
