use std::io::{self, Cursor, Write};

use image::codecs::png::PngEncoder;
use image::{ImageEncoder, ImageFormat, ImageReader, Limits};

use super::{ClipboardImage, ClipboardImageError, ImageLimits};

pub(super) fn convert(
    data: &[u8],
    format: ImageFormat,
    limits: ImageLimits,
) -> Result<ClipboardImage, ClipboardImageError> {
    let limit = if format == ImageFormat::Tiff {
        limits.max_tiff_bytes
    } else {
        limits.max_png_bytes
    };
    if data.len() > limit {
        return Err(ClipboardImageError::Invalid);
    }
    let (width, height) = ImageReader::with_format(Cursor::new(data), format)
        .into_dimensions()
        .map_err(|_| ClipboardImageError::Invalid)?;
    dimensions(width, height, limits)?;
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut decoding = Limits::default();
    decoding.max_image_width = Some(limits.max_dimension);
    decoding.max_image_height = Some(limits.max_dimension);
    decoding.max_alloc = Some(limits.max_alloc());
    reader.limits(decoding);
    let decoded = reader.decode().map_err(|_| ClipboardImageError::Invalid)?;
    encode(
        decoded.as_bytes(),
        width,
        height,
        decoded.color().into(),
        limits,
    )
}

pub(super) fn dimensions(
    width: u32,
    height: u32,
    limits: ImageLimits,
) -> Result<(), ClipboardImageError> {
    if width == 0
        || height == 0
        || width > limits.max_dimension
        || height > limits.max_dimension
        || u64::from(width) * u64::from(height) > limits.max_pixels
    {
        return Err(ClipboardImageError::Invalid);
    }
    Ok(())
}

pub(super) fn encode(
    pixels: &[u8],
    width: u32,
    height: u32,
    color: image::ExtendedColorType,
    limits: ImageLimits,
) -> Result<ClipboardImage, ClipboardImageError> {
    let mut png = Encoded {
        bytes: Vec::new(),
        limit: limits.max_png_bytes,
    };
    PngEncoder::new(&mut png)
        .write_image(pixels, width, height, color)
        .map_err(|_| ClipboardImageError::Invalid)?;
    Ok(ClipboardImage { png: png.bytes })
}

struct Encoded {
    bytes: Vec<u8>,
    limit: usize,
}

impl Write for Encoded {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.bytes.len().saturating_add(bytes.len()) > self.limit {
            return Err(io::Error::other("encoded image is too large"));
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clipboard_image::{MAX_DIMENSION, MAX_PNG_BYTES};

    const TERMINAL: ImageLimits = ImageLimits::TERMINAL;
    const DESKTOP: ImageLimits = ImageLimits::DESKTOP;

    #[test]
    fn validates_decodes_and_normalizes_png_with_bounded_dimensions() {
        let source = encode(
            &[0, 255, 0, 255],
            1,
            1,
            image::ExtendedColorType::Rgba8,
            TERMINAL,
        )
        .unwrap();
        let image = convert(&source.png, ImageFormat::Png, TERMINAL).unwrap();
        assert_eq!(
            image::load_from_memory(&image.png)
                .unwrap()
                .to_rgba8()
                .as_raw(),
            &[0, 255, 0, 255]
        );
        assert!(convert(b"invalid", ImageFormat::Png, TERMINAL).is_err());
        assert!(dimensions(MAX_DIMENSION + 1, 1, TERMINAL).is_err());
        assert!(dimensions(8192, 8192, TERMINAL).is_err());
        assert!(convert(&vec![0; MAX_PNG_BYTES + 1], ImageFormat::Png, TERMINAL).is_err());
    }

    #[test]
    fn converts_large_retina_tiff_without_changing_pixels() {
        let mut source = Cursor::new(Vec::new());
        let pixels = vec![255; 3000 * 1000 * 4];
        image::codecs::tiff::TiffEncoder::new(&mut source)
            .write_image(&pixels, 3000, 1000, image::ExtendedColorType::Rgba8)
            .unwrap();
        assert!(source.get_ref().len() > MAX_PNG_BYTES);
        let image = convert(source.get_ref(), ImageFormat::Tiff, TERMINAL).unwrap();
        assert!(image.png.len() < MAX_PNG_BYTES);
        assert_eq!(
            image::load_from_memory(&image.png)
                .unwrap()
                .to_rgba8()
                .as_raw(),
            &pixels
        );
    }

    /// A screenshot of a whole 6K display, as macOS puts it on the clipboard (TIFF).
    fn screenshot_6k() -> Vec<u8> {
        let (width, height) = (6016, 3384);
        let mut pixels = vec![0u8; width * height * 4];
        for (index, pixel) in pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let row = (index / width) as u8;
            *pixel = [row, 40, 200, 255];
        }
        let mut source = Cursor::new(Vec::new());
        image::codecs::tiff::TiffEncoder::new(&mut source)
            .write_image(
                &pixels,
                width as u32,
                height as u32,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        source.into_inner()
    }

    #[test]
    fn a_6k_screenshot_pastes_into_a_desktop_window_but_not_a_terminal() {
        assert!(dimensions(6016, 3384, DESKTOP).is_ok());
        assert!(dimensions(6016, 3384, TERMINAL).is_err());
        assert!(dimensions(DESKTOP.max_dimension + 1, 1, DESKTOP).is_err());
        assert!(
            dimensions(16_384, 16_384, DESKTOP).is_err(),
            "beyond the pixels"
        );
        let tiff = screenshot_6k();
        assert!(convert(&tiff, ImageFormat::Tiff, TERMINAL).is_err());
        let image = convert(&tiff, ImageFormat::Tiff, DESKTOP).unwrap();
        assert!(image.png.len() <= DESKTOP.max_png_bytes);
        let decoded = image::load_from_memory(&image.png).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (6016, 3384));
    }

    #[test]
    fn the_terminal_keeps_its_limits() {
        assert_eq!(TERMINAL.max_png_bytes, 8 * 1024 * 1024);
        assert_eq!(TERMINAL.max_pixels, 16 * 1024 * 1024);
        assert_eq!(TERMINAL.max_alloc(), 128 * 1024 * 1024, "as before");
        assert_eq!(
            ClipboardImageError::Invalid.to_string(),
            "paste a valid image up to 8 MiB and 16 megapixels"
        );
    }
}
