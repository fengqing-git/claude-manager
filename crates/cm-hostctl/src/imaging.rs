//! Screenshots as Claude sees them: scaled down, encoded, and mapped back to the screen.

use std::collections::VecDeque;
use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::FilterType;
use image::{ExtendedColorType, ImageEncoder, RgbaImage};

use crate::platform::{Frame, Point, Rect};

/// Screenshots remembered for converting clicks; older ones are forgotten.
const RECENT_SHOTS: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImageFormat {
    Jpeg { quality: u8 },
    Png,
}

pub(crate) struct Encoded {
    pub(crate) data: Vec<u8>,
    pub(crate) mime: &'static str,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum ImagingError {
    #[error("the captured image is malformed ({width}×{height}, {bytes} bytes)")]
    Malformed {
        width: u32,
        height: u32,
        bytes: usize,
    },
    #[error("could not encode the screenshot")]
    Encode(#[source] image::ImageError),
}

/// Scales `frame` so its longer side is at most `max_size` pixels, then encodes it.
pub(crate) fn encode(
    frame: Frame,
    max_size: u32,
    format: ImageFormat,
) -> Result<Encoded, ImagingError> {
    let Frame {
        width,
        height,
        rgba,
        ..
    } = frame;
    let bytes = rgba.len();
    let image = RgbaImage::from_raw(width, height, rgba).ok_or(ImagingError::Malformed {
        width,
        height,
        bytes,
    })?;
    let (target_width, target_height) = fit(width, height, max_size);
    let image = if (target_width, target_height) == (width, height) {
        image
    } else {
        image::imageops::resize(&image, target_width, target_height, FilterType::Triangle)
    };
    let mut data = Vec::new();
    let mime = match format {
        ImageFormat::Jpeg { quality } => {
            let rgb: Vec<u8> = image
                .pixels()
                .flat_map(|pixel| [pixel[0], pixel[1], pixel[2]])
                .collect();
            JpegEncoder::new_with_quality(Cursor::new(&mut data), quality)
                .write_image(&rgb, target_width, target_height, ExtendedColorType::Rgb8)
                .map_err(ImagingError::Encode)?;
            "image/jpeg"
        }
        ImageFormat::Png => {
            PngEncoder::new_with_quality(
                Cursor::new(&mut data),
                CompressionType::Fast,
                PngFilter::Adaptive,
            )
            .write_image(
                image.as_raw(),
                target_width,
                target_height,
                ExtendedColorType::Rgba8,
            )
            .map_err(ImagingError::Encode)?;
            "image/png"
        }
    };
    Ok(Encoded {
        data,
        mime,
        width: target_width,
        height: target_height,
    })
}

/// The size that keeps the aspect ratio with the longer side at most `max_size`.
pub(crate) fn fit(width: u32, height: u32, max_size: u32) -> (u32, u32) {
    let longer = width.max(height);
    if longer <= max_size || longer == 0 {
        return (width, height);
    }
    let scale = f64::from(max_size) / f64::from(longer);
    let scaled = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    (scaled(width), scaled(height))
}

/// A screenshot Claude may point into.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Shot {
    pub(crate) id: u32,
    pub(crate) width: u32,
    pub(crate) height: u32,
    /// The part of the screen it shows, in global coordinates.
    pub(crate) bounds: Rect,
    /// The process whose window it shows; `None` for displays and regions.
    pub(crate) owner: Option<u32>,
}

impl Shot {
    /// The screen point under pixel (`x`, `y`) of the image.
    pub(crate) fn screen_point(&self, x: f64, y: f64) -> Point {
        Point {
            x: self.bounds.x + x * self.bounds.width / f64::from(self.width),
            y: self.bounds.y + y * self.bounds.height / f64::from(self.height),
        }
    }

    pub(crate) fn contains_pixel(&self, x: f64, y: f64) -> bool {
        x >= 0.0 && y >= 0.0 && x <= f64::from(self.width) && y <= f64::from(self.height)
    }
}

#[derive(Debug, Default)]
pub(crate) struct Shots {
    next: u32,
    recent: VecDeque<Shot>,
}

impl Shots {
    pub(crate) fn add(
        &mut self,
        width: u32,
        height: u32,
        bounds: Rect,
        owner: Option<u32>,
    ) -> Shot {
        self.next += 1;
        let shot = Shot {
            id: self.next,
            width,
            height,
            bounds,
            owner,
        };
        self.recent.push_back(shot);
        if self.recent.len() > RECENT_SHOTS {
            self.recent.pop_front();
        }
        shot
    }

    /// The shot with `id`, or the latest one.
    pub(crate) fn get(&self, id: Option<u32>) -> Option<Shot> {
        match id {
            Some(id) => self.recent.iter().find(|shot| shot.id == id).copied(),
            None => self.recent.back().copied(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(width: u32, height: u32) -> Frame {
        Frame {
            width,
            height,
            rgba: vec![200; (width * height * 4) as usize],
            bounds: Rect {
                x: 0.0,
                y: 0.0,
                width: f64::from(width) / 2.0,
                height: f64::from(height) / 2.0,
            },
        }
    }

    #[test]
    fn fits_the_longer_side_and_keeps_the_ratio() {
        assert_eq!(fit(5120, 2880, 1568), (1568, 882));
        assert_eq!(fit(800, 600, 1568), (800, 600));
        assert_eq!(fit(100, 4000, 1000), (25, 1000));
    }

    #[test]
    fn encodes_scaled_jpeg_and_png() {
        let jpeg = encode(frame(400, 200), 100, ImageFormat::Jpeg { quality: 80 }).unwrap();
        assert_eq!((jpeg.width, jpeg.height), (100, 50));
        assert_eq!(jpeg.mime, "image/jpeg");
        assert_eq!(&jpeg.data[..2], &[0xFF, 0xD8]);
        let png = encode(frame(10, 10), 100, ImageFormat::Png).unwrap();
        assert_eq!(&png.data[1..4], b"PNG");
        assert!(
            encode(
                Frame {
                    rgba: vec![0; 3],
                    ..frame(2, 2)
                },
                100,
                ImageFormat::Png
            )
            .is_err()
        );
    }

    #[test]
    fn maps_image_pixels_to_the_screen_across_scaling_and_offsets() {
        // A 2560×1440-point display at 2×, shown 1568 pixels wide, to the left of the main one.
        let shot = Shot {
            id: 1,
            width: 1568,
            height: 882,
            bounds: Rect {
                x: -2560.0,
                y: 0.0,
                width: 2560.0,
                height: 1440.0,
            },
            owner: None,
        };
        assert_eq!(
            shot.screen_point(784.0, 441.0),
            Point {
                x: -1280.0,
                y: 720.0
            }
        );
        assert!(shot.contains_pixel(1568.0, 0.0));
        assert!(!shot.contains_pixel(-1.0, 0.0));
    }

    #[test]
    fn remembers_recent_shots_only() {
        let mut shots = Shots::default();
        let bounds = Rect {
            x: 0.0,
            y: 0.0,
            width: 1.0,
            height: 1.0,
        };
        for _ in 0..20 {
            shots.add(1, 1, bounds, None);
        }
        assert_eq!(shots.get(None).map(|shot| shot.id), Some(20));
        assert!(shots.get(Some(1)).is_none());
        assert!(shots.get(Some(5)).is_some());
    }
}
