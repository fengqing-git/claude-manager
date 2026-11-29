//! Decoding a picture someone handed the daemon (an account's avatar, an image for a helper, a
//! report's screenshot) so that a few bytes can never claim a huge canvas: the canvas is checked
//! against [`Bounds`] before its pixels are allocated. `image` applies `Limits::max_alloc` to that
//! buffer only in `ImageReader::decode`, which cannot also tell the picture's orientation.

use std::io::Cursor;

use image::{DynamicImage, ImageDecoder, ImageError, ImageFormat, ImageReader, Limits};

/// What one picture may take once decoded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Bounds {
    /// Longest edge, in pixels.
    pub(crate) max_edge: u32,
    /// Width times height.
    pub(crate) max_pixels: u64,
    /// The decoded pixels: 16-bit channels take 8 bytes a pixel.
    pub(crate) max_bytes: u64,
}

impl Bounds {
    /// A 48-megapixel phone photo fits; a 16-bit canvas of that size or a decompression bomb
    /// does not.
    pub(crate) const PHOTO: Self = Self {
        max_edge: 16_384,
        max_pixels: 50_000_000,
        max_bytes: 256 * 1024 * 1024,
    };
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refused {
    #[error("the picture can't be read")]
    Unreadable,
    #[error("the picture is empty or larger than allowed")]
    TooLarge,
}

/// `bytes` as a picture of `format` within `bounds`, turned upright as its metadata says.
/// Blocking.
pub(crate) fn decode(
    bytes: &[u8],
    format: ImageFormat,
    bounds: Bounds,
) -> Result<DynamicImage, Refused> {
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = Limits::default();
    limits.max_image_width = Some(bounds.max_edge);
    limits.max_image_height = Some(bounds.max_edge);
    limits.max_alloc = Some(bounds.max_bytes);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|error| refusal(&error))?;
    let (width, height) = decoder.dimensions();
    let is_too_large = width == 0
        || height == 0
        || u64::from(width) * u64::from(height) > bounds.max_pixels
        || decoder.total_bytes() > bounds.max_bytes;
    if is_too_large {
        return Err(Refused::TooLarge);
    }
    let orientation = decoder.orientation().map_err(|error| refusal(&error))?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|error| refusal(&error))?;
    picture.apply_orientation(orientation);
    Ok(picture)
}

fn refusal(error: &ImageError) -> Refused {
    match error {
        ImageError::Limits(_) => Refused::TooLarge,
        _ => Refused::Unreadable,
    }
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;
    use crate::avatar::picture::tests_support::deep_png_with_size;

    #[test]
    fn a_huge_canvas_is_refused_before_its_pixels_are_allocated() {
        // 2 GiB of pixels behind a few bytes: refused from the header alone.
        let bomb = deep_png_with_size(16_384, 16_384);
        assert!(bomb.len() < 100);
        assert_eq!(
            decode(&bomb, ImageFormat::Png, Bounds::PHOTO).unwrap_err(),
            Refused::TooLarge
        );
        // Few enough pixels, but 16-bit channels take too many bytes.
        let deep = deep_png_with_size(7_000, 7_000);
        assert_eq!(
            decode(&deep, ImageFormat::Png, Bounds::PHOTO).unwrap_err(),
            Refused::TooLarge
        );
        assert!(decode(&deep_png_with_size(0, 10), ImageFormat::Png, Bounds::PHOTO).is_err());
        for (width, height) in [(16_385, 10), (10, 100_000)] {
            assert_eq!(
                decode(
                    &deep_png_with_size(width, height),
                    ImageFormat::Png,
                    Bounds::PHOTO
                )
                .unwrap_err(),
                Refused::TooLarge,
                "{width}x{height}"
            );
        }
    }

    #[test]
    fn a_real_picture_decodes_and_garbage_does_not() {
        let mut png = Vec::new();
        RgbaImage::from_pixel(3, 2, Rgba([1, 2, 3, 255]))
            .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
            .unwrap();
        let picture = decode(&png, ImageFormat::Png, Bounds::PHOTO).unwrap();
        assert_eq!((picture.width(), picture.height()), (3, 2));
        assert_eq!(
            decode(b"\x89PNG\r\n\x1a\nbroken", ImageFormat::Png, Bounds::PHOTO).unwrap_err(),
            Refused::Unreadable
        );
        let tight = Bounds {
            max_edge: 16_384,
            max_pixels: 5,
            max_bytes: 1024,
        };
        assert_eq!(
            decode(&png, ImageFormat::Png, tight).unwrap_err(),
            Refused::TooLarge
        );
    }
}
