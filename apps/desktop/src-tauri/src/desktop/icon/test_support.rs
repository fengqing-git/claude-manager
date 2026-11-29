//! Stand-ins for what Linux sends, drawn in code: the real Claude Desktop icon is only ever
//! read from the guest at run time, never kept in the repository.

use std::io::Cursor;

use image::{ImageFormat, Rgba, RgbaImage};

use super::canvas::{Canvas, Paint};
use super::layout::{Layout, body_bounds};
use super::shape::Squircle;

/// A macOS-style app icon like Claude Desktop's: a terracotta rounded square on the app-icon
/// grid with a soft shadow under it and a white disc in the middle.
pub(super) fn guest_icon(side: u32) -> RgbaImage {
    let body = body_bounds(Layout::Dock, side);
    let shape = Squircle::new(body.left, body.top, body.width(), 0.225);
    let lifted = shape.shifted(0.0, f64::from(side) * 0.01);
    let middle = f64::from(side) / 2.0;
    let mut canvas = Canvas::new(side);
    for y in 0..side {
        for x in 0..side {
            let (center_x, center_y) = (f64::from(x) + 0.5, f64::from(y) + 0.5);
            let shadow = Paint::black(0.25 * lifted.coverage(center_x, center_y));
            let disc = super::shape::edge_coverage(
                (center_x - middle).hypot(center_y - middle) - f64::from(side) * 0.18,
            );
            let fill = Paint::white(1.0)
                .scaled(disc)
                .over(Paint::opaque(0.85, 0.47, 0.34));
            canvas.blend(x, y, shadow);
            canvas.blend(x, y, fill.scaled(shape.coverage(center_x, center_y)));
        }
    }
    canvas.to_image()
}

pub(super) fn png(image: &RgbaImage) -> Vec<u8> {
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
        .expect("an in-memory PNG encodes");
    bytes
}

pub(super) fn solid(width: u32, height: u32, colour: [u8; 4]) -> RgbaImage {
    RgbaImage::from_pixel(width, height, Rgba(colour))
}
