//! A PNG on its way to this computer's clipboard, which takes pixels.

use std::io::Cursor;

use cm_platform::clipboard_image::ImageLimits;
use image::error::{LimitError, LimitErrorKind};
use image::{ImageError, ImageFormat, ImageReader, Limits};
use tauri::image::Image;

/// The largest image it takes: as large as a paste into a desktop window.
const LIMITS: ImageLimits = ImageLimits::DESKTOP;

/// The pixels of a PNG within the size limits, checked before they are allocated: one past them
/// is [`ImageError::Limits`].
pub(crate) fn decode(png: &[u8]) -> Result<Image<'static>, ImageError> {
    let mut reader = ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(LIMITS.max_dimension);
    limits.max_image_height = Some(LIMITS.max_dimension);
    // The pixels at 16 bits a channel.
    limits.max_alloc = Some(LIMITS.max_pixels * 8);
    reader.limits(limits);
    let decoded = reader.decode()?;
    let (width, height) = (decoded.width(), decoded.height());
    if u64::from(width) * u64::from(height) > LIMITS.max_pixels {
        return Err(ImageError::Limits(LimitError::from_kind(
            LimitErrorKind::DimensionError,
        )));
    }
    Ok(Image::new_owned(
        decoded.into_rgba8().into_raw(),
        width,
        height,
    ))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        image::RgbaImage::from_pixel(width, height, image::Rgba([1, 2, 3, 255]))
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn decodes_a_copied_png_within_the_limits() {
        let decoded = decode(&png(3, 2)).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (3, 2));
        assert_eq!(&decoded.rgba()[..4], &[1, 2, 3, 255]);
        assert!(decode(b"not a png").is_err());
        assert!(
            matches!(
                decode(&png(LIMITS.max_dimension + 1, 1)),
                Err(ImageError::Limits(_))
            ),
            "wider than allowed"
        );
        assert!(decode(&png(6016, 3384)).is_ok(), "a 6K screenshot");
    }
}
