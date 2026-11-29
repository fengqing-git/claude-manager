//! An account's picture as a phone shows it (`account.avatar`): the kept square made small, as a
//! PNG when that fits an answer, else as a JPEG of falling quality on white. Written anew from its
//! pixels, so it carries nothing but them.

use cm_chat_proto::ImageType;
use cm_proto::ApiError;
use cm_remote::api::limits::{AVATAR_SIDE, MAX_AVATAR_BYTES};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::{DynamicImage, ImageEncoder, Rgb, RgbImage};

use super::picture;

/// JPEG qualities to try, best first, when the PNG is too large.
const JPEG_QUALITIES: [u8; 4] = [85, 70, 55, 40];

/// The picture to send, by the version of the kept file it was made from.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Small {
    pub(crate) version: String,
    pub(crate) media_type: ImageType,
    pub(crate) size: u32,
    pub(crate) bytes: Vec<u8>,
}

impl std::fmt::Debug for Small {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Small")
            .field("version", &self.version)
            .field("media_type", &self.media_type)
            .field("size", &self.size)
            .field("bytes", &self.bytes.len())
            .finish()
    }
}

/// [`shrink`] off the async threads, with the pictures being prepared.
pub(crate) async fn small(png: Vec<u8>) -> Result<Small, ApiError> {
    let _permit = picture::WORKERS
        .acquire()
        .await
        .map_err(|_| ApiError::internal("picture preparation stopped"))?;
    tokio::task::spawn_blocking(move || {
        let version = picture::version_of(&png);
        let (media_type, size, bytes) = shrink(&png)?;
        Ok(Small {
            version,
            media_type,
            size,
            bytes,
        })
    })
    .await
    .map_err(|_| ApiError::internal("picture preparation did not finish"))?
}

/// The largest centred square of `kept`, at most [`AVATAR_SIDE`] pixels and
/// [`MAX_AVATAR_BYTES`]. Blocking.
pub(crate) fn shrink(kept: &[u8]) -> Result<(ImageType, u32, Vec<u8>), ApiError> {
    let decoded = picture::decode(kept)?;
    let square = picture::square(decoded.width(), decoded.height(), None)?;
    let cut = decoded.crop_imm(square.x, square.y, square.size, square.size);
    drop(decoded);
    let side = square.size.min(AVATAR_SIDE);
    let small = if square.size > side {
        cut.resize_exact(side, side, FilterType::Lanczos3)
    } else {
        cut
    };
    let png = picture::encode(&small)?;
    if png.len() <= MAX_AVATAR_BYTES {
        return Ok((ImageType::Png, side, png));
    }
    let flat = on_white(&small);
    for quality in JPEG_QUALITIES {
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, quality)
            .write_image(
                flat.as_raw(),
                flat.width(),
                flat.height(),
                image::ExtendedColorType::Rgb8,
            )
            .map_err(|_| ApiError::internal("the picture could not be written as JPEG"))?;
        if jpeg.len() <= MAX_AVATAR_BYTES {
            return Ok((ImageType::Jpeg, side, jpeg));
        }
    }
    Err(ApiError::internal(
        "the picture stays too large for a phone",
    ))
}

/// JPEG has no transparency: what shows through is white, as on a light screen.
fn on_white(picture: &DynamicImage) -> RgbImage {
    let rgba = picture.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [red, green, blue, alpha] = rgba.get_pixel(x, y).0;
        let blend = |channel: u8| {
            let shown = u16::from(channel) * u16::from(alpha) + 255 * (255 - u16::from(alpha));
            u8::try_from(shown / 255).unwrap_or(u8::MAX)
        };
        Rgb([blend(red), blend(green), blend(blue)])
    })
}

#[cfg(test)]
#[path = "phone_tests.rs"]
mod tests;
