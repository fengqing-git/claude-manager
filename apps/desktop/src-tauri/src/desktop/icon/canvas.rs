//! A small premultiplied canvas. Every layer of the icon is blended source-over here, in the
//! gamma-encoded space browsers and AppKit blend in, so edges look as they do in the app.

use image::imageops::FilterType;
use image::{Rgba, Rgba32FImage, RgbaImage};

/// A premultiplied colour, each channel 0..=1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct Paint {
    red: f32,
    green: f32,
    blue: f32,
    alpha: f32,
}

impl Paint {
    pub(super) const CLEAR: Self = Self::premultiplied(0.0, 0.0, 0.0, 0.0);

    pub(super) const fn premultiplied(red: f32, green: f32, blue: f32, alpha: f32) -> Self {
        Self {
            red,
            green,
            blue,
            alpha,
        }
    }

    pub(super) const fn opaque(red: f32, green: f32, blue: f32) -> Self {
        Self::premultiplied(red, green, blue, 1.0)
    }

    pub(super) const fn white(alpha: f32) -> Self {
        Self::premultiplied(alpha, alpha, alpha, alpha)
    }

    pub(super) const fn black(alpha: f32) -> Self {
        Self::premultiplied(0.0, 0.0, 0.0, alpha)
    }

    /// From straight-alpha 8-bit RGBA.
    pub(super) fn from_rgba8([red, green, blue, alpha]: [u8; 4]) -> Self {
        let alpha = f32::from(alpha) / 255.0;
        let channel = |value: u8| f32::from(value) / 255.0 * alpha;
        Self::premultiplied(channel(red), channel(green), channel(blue), alpha)
    }

    /// The mean of `samples` premultiplied 8-bit RGBA pixels, from their channel sums.
    pub(super) fn from_premultiplied_average(sum: [u32; 4], samples: u32) -> Self {
        let scale = 1.0 / (255.0 * samples.max(1) as f32);
        let [red, green, blue, alpha] = sum.map(|total| total as f32 * scale);
        Self::premultiplied(red, green, blue, alpha).clamped()
    }

    pub(super) fn alpha(self) -> f32 {
        self.alpha
    }

    /// The same paint at `factor` of its opacity (coverage, or a layer's opacity).
    pub(super) fn scaled(self, factor: f32) -> Self {
        let factor = factor.clamp(0.0, 1.0);
        Self::premultiplied(
            self.red * factor,
            self.green * factor,
            self.blue * factor,
            self.alpha * factor,
        )
    }

    /// Source-over: `self` painted on top of `below`.
    pub(super) fn over(self, below: Self) -> Self {
        let rest = 1.0 - self.alpha;
        Self::premultiplied(
            self.red + below.red * rest,
            self.green + below.green * rest,
            self.blue + below.blue * rest,
            self.alpha + below.alpha * rest,
        )
    }

    /// Mixes towards `other` by `amount` (0 keeps `self`).
    pub(super) fn mix(self, other: Self, amount: f32) -> Self {
        let amount = amount.clamp(0.0, 1.0);
        let lerp = |from: f32, to: f32| from + (to - from) * amount;
        Self::premultiplied(
            lerp(self.red, other.red),
            lerp(self.green, other.green),
            lerp(self.blue, other.blue),
            lerp(self.alpha, other.alpha),
        )
    }

    /// Resampling filters overshoot; a premultiplied colour never exceeds its alpha.
    fn clamped(self) -> Self {
        let alpha = self.alpha.clamp(0.0, 1.0);
        let channel = |value: f32| value.clamp(0.0, alpha);
        Self::premultiplied(
            channel(self.red),
            channel(self.green),
            channel(self.blue),
            alpha,
        )
    }

    /// Straight-alpha 8-bit RGBA.
    pub(super) fn to_rgba8(self) -> [u8; 4] {
        let paint = self.clamped();
        let alpha = (paint.alpha * 255.0).round();
        if alpha <= 0.0 {
            return [0, 0, 0, 0];
        }
        let channel = |value: f32| ((value / paint.alpha) * 255.0).round().clamp(0.0, 255.0) as u8;
        [
            channel(paint.red),
            channel(paint.green),
            channel(paint.blue),
            alpha as u8,
        ]
    }
}

/// A square of an image in its own pixels; it may reach past the image, which is clear there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Region {
    pub(super) left: i64,
    pub(super) top: i64,
    pub(super) side: u32,
}

impl Region {
    pub(super) fn whole(image: &RgbaImage) -> Self {
        Self {
            left: 0,
            top: 0,
            side: image.width().max(image.height()),
        }
    }
}

pub(super) struct Canvas {
    side: u32,
    pixels: Vec<Paint>,
}

impl Canvas {
    pub(super) fn new(side: u32) -> Self {
        Self {
            side,
            pixels: vec![Paint::CLEAR; pixel_count(side)],
        }
    }

    /// `region` of `image`, resampled to fill a canvas of `side` pixels.
    pub(super) fn from_image(image: &RgbaImage, region: Region, side: u32) -> Self {
        Self {
            side,
            pixels: resample(image, region, side),
        }
    }

    pub(super) fn side(&self) -> u32 {
        self.side
    }

    pub(super) fn get(&self, x: u32, y: u32) -> Paint {
        self.index(x, y)
            .map_or(Paint::CLEAR, |index| self.pixels[index])
    }

    /// Paints `paint` over the pixel.
    pub(super) fn blend(&mut self, x: u32, y: u32, paint: Paint) {
        if let Some(index) = self.index(x, y) {
            self.pixels[index] = paint.over(self.pixels[index]);
        }
    }

    /// Keeps `keep` of the pixel: cuts a soft-edged hole for a badge's gap.
    pub(super) fn fade(&mut self, x: u32, y: u32, keep: f32) {
        if let Some(index) = self.index(x, y) {
            self.pixels[index] = self.pixels[index].scaled(keep);
        }
    }

    pub(super) fn to_image(&self) -> RgbaImage {
        RgbaImage::from_fn(self.side, self.side, |x, y| Rgba(self.get(x, y).to_rgba8()))
    }

    fn index(&self, x: u32, y: u32) -> Option<usize> {
        (x < self.side && y < self.side).then(|| y as usize * self.side as usize + x as usize)
    }
}

fn pixel_count(side: u32) -> usize {
    side as usize * side as usize
}

/// Premultiplied pixels of `region` of `image` at `side` × `side`. Large regions are first
/// box-averaged to twice the target, so the high-quality filter never runs on a huge buffer.
pub(super) fn resample(image: &RgbaImage, region: Region, side: u32) -> Vec<Paint> {
    if side == 0 || region.side == 0 {
        return Vec::new();
    }
    let intermediate = region.side.min(side.saturating_mul(2)).max(1);
    let mut buffer = Rgba32FImage::new(intermediate, intermediate);
    for (x, y, pixel) in buffer.enumerate_pixels_mut() {
        let paint = box_average(image, region, intermediate, x, y);
        *pixel = Rgba([paint.red, paint.green, paint.blue, paint.alpha]);
    }
    let resized = if intermediate == side {
        buffer
    } else {
        image::imageops::resize(&buffer, side, side, FilterType::Lanczos3)
    };
    resized
        .pixels()
        .map(|&Rgba([red, green, blue, alpha])| {
            Paint::premultiplied(red, green, blue, alpha).clamped()
        })
        .collect()
}

/// The premultiplied average of the source pixels under one pixel of an `intermediate`-sided
/// grid laid over `region`.
fn box_average(image: &RgbaImage, region: Region, intermediate: u32, x: u32, y: u32) -> Paint {
    let span = |index: u32| {
        let start = u64::from(index) * u64::from(region.side) / u64::from(intermediate);
        let end = (u64::from(index) + 1) * u64::from(region.side) / u64::from(intermediate);
        (start, end.max(start + 1))
    };
    let ((left, right), (top, bottom)) = (span(x), span(y));
    let mut sum = [0.0f32; 4];
    let mut count = 0.0f32;
    for source_y in top..bottom {
        for source_x in left..right {
            count += 1.0;
            let (Ok(column), Ok(row)) = (
                u32::try_from(region.left + source_x as i64),
                u32::try_from(region.top + source_y as i64),
            ) else {
                continue;
            };
            if column >= image.width() || row >= image.height() {
                continue;
            }
            let paint = Paint::from_rgba8(image.get_pixel(column, row).0);
            sum[0] += paint.red;
            sum[1] += paint.green;
            sum[2] += paint.blue;
            sum[3] += paint.alpha;
        }
    }
    let [red, green, blue, alpha] = sum.map(|total| total / count.max(1.0));
    Paint::premultiplied(red, green, blue, alpha)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blends_source_over_with_premultiplied_alpha() {
        let half_white = Paint::white(0.5);
        let result = half_white.over(Paint::opaque(0.0, 0.0, 1.0));
        assert_eq!(result.to_rgba8(), [128, 128, 255, 255]);
        assert_eq!(Paint::CLEAR.over(half_white), half_white);
        assert_eq!(Paint::black(0.0).to_rgba8(), [0, 0, 0, 0]);
    }

    #[test]
    fn keeps_straight_colour_through_a_round_trip() {
        let colour = [200, 100, 50, 128];
        assert_eq!(Paint::from_rgba8(colour).to_rgba8(), colour);
    }

    #[test]
    fn resamples_without_dark_fringes_from_clear_pixels() {
        // Red on the left, fully clear black on the right: a straight-alpha resize would pull
        // the black into the edge; premultiplied it stays red, only fainter.
        let image = RgbaImage::from_fn(64, 64, |x, _| {
            if x < 32 {
                Rgba([255, 0, 0, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let canvas = Canvas::from_image(&image, Region::whole(&image), 8);
        for x in 0..8 {
            let [red, green, blue, alpha] = canvas.get(x, 4).to_rgba8();
            if alpha > 8 {
                assert!(red > 240 && green < 8 && blue < 8, "pixel {x} stays red");
            }
        }
    }

    #[test]
    fn regions_past_the_image_are_clear() {
        let image = RgbaImage::from_pixel(10, 10, Rgba([0, 255, 0, 255]));
        let region = Region {
            left: -10,
            top: -10,
            side: 30,
        };
        let canvas = Canvas::from_image(&image, region, 30);
        assert_eq!(canvas.get(0, 0).alpha(), 0.0);
        assert_eq!(canvas.get(15, 15).to_rgba8(), [0, 255, 0, 255]);
    }
}
