//! Claude Desktop's icon as Linux sends it: untrusted bytes, checked before anything sizable is
//! allocated for them.

use std::io::Cursor;

use cm_desktop_wire::MAX_APP_ICON_BYTES;
use image::{ImageFormat, ImageReader, Limits, Rgba, RgbaImage};

use super::IconError;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const MIN_SIDE: u32 = 16;
const MAX_SIDE: u32 = 1024;
/// The longer side over the shorter at most: icons are square, give or take a shadow.
const MAX_ASPECT: f64 = 1.25;
/// What decoding may allocate: the largest icon at 16 bits a channel.
const MAX_DECODE_BYTES: u64 = MAX_SIDE as u64 * MAX_SIDE as u64 * 8;

/// The icon's pixels, padded to a square when its sides differ a little.
pub(crate) fn decode_guest_icon(png: &[u8]) -> Result<RgbaImage, IconError> {
    if png.len() > MAX_APP_ICON_BYTES {
        return Err(IconError::TooLarge {
            bytes: png.len(),
            limit: MAX_APP_ICON_BYTES,
        });
    }
    if !png.starts_with(PNG_SIGNATURE) {
        return Err(IconError::NotPng);
    }
    // Reading the header allocates nothing, so sizes are told apart before the limits apply.
    let (width, height) = ImageReader::with_format(Cursor::new(png), ImageFormat::Png)
        .into_dimensions()
        .map_err(IconError::Decode)?;
    check_dimensions(width, height)?;
    let decoded = limited_reader(png).decode().map_err(IconError::Decode)?;
    // The header said one thing; make sure the pixels agree.
    check_dimensions(decoded.width(), decoded.height())?;
    Ok(squared(decoded.into_rgba8()))
}

fn limited_reader(png: &[u8]) -> ImageReader<Cursor<&[u8]>> {
    let mut reader = ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    reader
}

fn check_dimensions(width: u32, height: u32) -> Result<(), IconError> {
    let sides = MIN_SIDE..=MAX_SIDE;
    let longer = f64::from(width.max(height));
    let shorter = f64::from(width.min(height));
    if sides.contains(&width) && sides.contains(&height) && longer <= shorter * MAX_ASPECT {
        Ok(())
    } else {
        Err(IconError::Dimensions { width, height })
    }
}

/// Centres a nearly square icon on a clear square, so everything after works on squares.
fn squared(image: RgbaImage) -> RgbaImage {
    let (width, height) = image.dimensions();
    if width == height {
        return image;
    }
    let side = width.max(height);
    let mut square = RgbaImage::from_pixel(side, side, Rgba([0, 0, 0, 0]));
    image::imageops::overlay(
        &mut square,
        &image,
        i64::from((side - width) / 2),
        i64::from((side - height) / 2),
    );
    square
}

#[cfg(test)]
mod tests {
    use super::super::test_support;
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        test_support::png(&test_support::solid(width, height, [200, 100, 80, 255]))
    }

    #[test]
    fn accepts_an_icon_shaped_like_claude_desktops() {
        let sent = test_support::guest_icon(256);
        let icon = decode_guest_icon(&test_support::png(&sent)).unwrap();
        assert_eq!(icon, sent);
        assert_eq!(icon.get_pixel(0, 0).0[3], 0, "the padding is clear");
        assert_eq!(icon.get_pixel(128, 40).0[3], 255);
    }

    #[test]
    fn rejects_what_is_not_a_png() {
        assert!(matches!(
            decode_guest_icon(b"GIF89a not a png"),
            Err(IconError::NotPng)
        ));
        let mut tiff = Vec::new();
        test_support::solid(32, 32, [0, 0, 0, 255])
            .write_to(&mut Cursor::new(&mut tiff), ImageFormat::Tiff)
            .unwrap();
        assert!(matches!(decode_guest_icon(&tiff), Err(IconError::NotPng)));
        let mut truncated = png(32, 32);
        truncated.truncate(40);
        assert!(matches!(
            decode_guest_icon(&truncated),
            Err(IconError::Decode(_))
        ));
    }

    #[test]
    fn rejects_more_bytes_than_linux_may_send() {
        let mut oversized = PNG_SIGNATURE.to_vec();
        oversized.resize(MAX_APP_ICON_BYTES + 1, 0);
        assert!(matches!(
            decode_guest_icon(&oversized),
            Err(IconError::TooLarge { .. })
        ));
    }

    #[test]
    fn rejects_huge_tiny_and_lopsided_icons() {
        for (width, height) in [(2048, 2048), (1025, 1024), (8, 8), (15, 16), (256, 128)] {
            assert!(
                matches!(
                    decode_guest_icon(&png(width, height)),
                    Err(IconError::Dimensions { .. })
                ),
                "{width}×{height}"
            );
        }
    }

    #[test]
    fn pads_a_nearly_square_icon_to_a_square() {
        let icon = decode_guest_icon(&png(100, 120)).unwrap();
        assert_eq!(icon.dimensions(), (120, 120));
        assert_eq!(icon.get_pixel(5, 60).0[3], 0);
        assert_eq!(icon.get_pixel(60, 60).0[3], 255);
    }
}
