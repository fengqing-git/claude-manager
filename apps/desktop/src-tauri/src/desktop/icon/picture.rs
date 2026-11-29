//! The account's own picture on its badge. The daemon keeps it as a square PNG; the bytes are
//! still bounded here, and any that do not decode leave the badge showing the initial.

use std::io::Cursor;

use image::{ImageFormat, ImageReader, Limits, RgbaImage};

use super::canvas::Region;

const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
const MAX_PICTURE_BYTES: usize = 8 << 20;
const MAX_PICTURE_SIDE: u32 = 4096;
/// The largest picture at 8 bits a channel.
const MAX_DECODE_BYTES: u64 = MAX_PICTURE_SIDE as u64 * MAX_PICTURE_SIDE as u64 * 4;

/// The picture's pixels, or `None` when the badge should show the initial instead.
pub(super) fn decode_picture(bytes: &[u8]) -> Option<RgbaImage> {
    if bytes.len() > MAX_PICTURE_BYTES || !bytes.starts_with(PNG_SIGNATURE) {
        tracing::debug!(
            bytes = bytes.len(),
            "the account picture is not a PNG within limits"
        );
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Png);
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_PICTURE_SIDE);
    limits.max_image_height = Some(MAX_PICTURE_SIDE);
    limits.max_alloc = Some(MAX_DECODE_BYTES);
    reader.limits(limits);
    match reader.decode() {
        Ok(decoded) if decoded.width() > 0 && decoded.height() > 0 => Some(decoded.into_rgba8()),
        Ok(_) => None,
        Err(error) => {
            tracing::debug!(%error, "the account picture did not decode");
            None
        }
    }
}

/// The largest centred square of the picture, as the avatar's `object-fit: cover` shows it.
pub(super) fn cover_region(picture: &RgbaImage) -> Region {
    let (width, height) = picture.dimensions();
    let side = width.min(height);
    Region {
        left: i64::from((width - side) / 2),
        top: i64::from((height - side) / 2),
        side,
    }
}

#[cfg(test)]
mod tests {
    use image::Rgba;

    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        RgbaImage::from_pixel(width, height, Rgba([10, 20, 30, 255]))
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn decodes_the_daemons_square_png() {
        let picture = decode_picture(&png(512, 512)).unwrap();
        assert_eq!(picture.dimensions(), (512, 512));
    }

    #[test]
    fn falls_back_on_anything_unusable() {
        assert!(decode_picture(b"").is_none());
        assert!(decode_picture(b"\xff\xd8\xff\xe0 a jpeg").is_none());
        assert!(
            decode_picture(&png(4097, 1)).is_none(),
            "wider than allowed"
        );
        let mut truncated = png(64, 64);
        truncated.truncate(30);
        assert!(decode_picture(&truncated).is_none());
        let mut oversized = PNG_SIGNATURE.to_vec();
        oversized.resize(MAX_PICTURE_BYTES + 1, 0);
        assert!(decode_picture(&oversized).is_none());
    }

    #[test]
    fn covers_with_the_centred_square() {
        let wide = RgbaImage::new(300, 100);
        assert_eq!(
            cover_region(&wide),
            Region {
                left: 100,
                top: 0,
                side: 100
            }
        );
    }
}
