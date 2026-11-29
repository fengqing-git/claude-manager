//! Turns a picture the user chose into an account's avatar: decoded within limits, cut to the
//! chosen square and written again as a plain square PNG, so nothing the original carried
//! (location, camera, editing history) is kept.

use cm_proto::{AVATAR_SIZE, ApiError, AvatarCrop, ErrorCode, MAX_AVATAR_INPUT_BYTES};
use image::codecs::png::{CompressionType, FilterType as PngFilter, PngEncoder};
use image::imageops::FilterType;
use image::{DynamicImage, ImageEncoder, ImageFormat};
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;

use crate::image_decode::{self, Bounds, Refused};

/// A square larger than this is first shrunk quickly, then finely, to keep big photos fast.
const FAST_SHRINK_ABOVE: u32 = AVATAR_SIZE * 4;
/// Characters of a version: the first 8 bytes of the file's SHA-256, in hex.
pub(crate) const VERSION_LEN: usize = 16;
/// Pixels the crop may stray past the picture's edge, for a client's rounding.
const CROP_SLACK: f64 = 1.0;
pub(crate) static WORKERS: Semaphore = Semaphore::const_new(2);

/// An avatar ready to keep: a square PNG and the version that names it.
pub(crate) struct Picture {
    pub(crate) png: Vec<u8>,
    pub(crate) version: String,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Picture")
            .field("version", &self.version)
            .field("bytes", &self.png.len())
            .finish()
    }
}

/// A square of whole pixels inside the picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Square {
    pub(crate) x: u32,
    pub(crate) y: u32,
    pub(crate) size: u32,
}

pub(crate) fn version_of(png: &[u8]) -> String {
    let digest = Sha256::digest(png);
    digest[..VERSION_LEN / 2]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// [`normalize`] off the async threads, two at a time.
pub(crate) async fn prepare(bytes: Vec<u8>, crop: Option<AvatarCrop>) -> Result<Picture, ApiError> {
    let _permit = WORKERS
        .acquire()
        .await
        .map_err(|_| ApiError::internal("picture preparation stopped"))?;
    tokio::task::spawn_blocking(move || normalize(&bytes, crop))
        .await
        .map_err(|_| ApiError::internal("picture preparation did not finish"))?
}

/// Blocking.
pub(crate) fn normalize(bytes: &[u8], crop: Option<AvatarCrop>) -> Result<Picture, ApiError> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_AVATAR_INPUT_BYTES {
        return Err(invalid("the picture is empty or larger than 10 MB"));
    }
    let picture = decode(bytes)?;
    let square = square(picture.width(), picture.height(), crop)?;
    let mut cut = picture.crop_imm(square.x, square.y, square.size, square.size);
    drop(picture);
    if square.size > FAST_SHRINK_ABOVE {
        cut = cut.thumbnail_exact(AVATAR_SIZE * 2, AVATAR_SIZE * 2);
    }
    let avatar = cut.resize_exact(AVATAR_SIZE, AVATAR_SIZE, FilterType::Lanczos3);
    let png = encode(&avatar)?;
    Ok(Picture {
        version: version_of(&png),
        png,
    })
}

/// A PNG, JPEG, WebP or GIF picture someone chose, within [`Bounds::PHOTO`] and upright;
/// `avatar_invalid` otherwise. Blocking.
pub(crate) fn decode(bytes: &[u8]) -> Result<DynamicImage, ApiError> {
    let format = match image::guess_format(bytes) {
        Ok(
            format @ (ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP | ImageFormat::Gif),
        ) => format,
        _ => return Err(invalid("not a PNG, JPEG, WebP or GIF picture")),
    };
    image_decode::decode(bytes, format, Bounds::PHOTO).map_err(|refused| match refused {
        Refused::TooLarge => invalid("the picture is empty or has too many pixels"),
        Refused::Unreadable => invalid("the picture can't be read"),
    })
}

/// The whole pixels of `crop` (the largest centered square without one), once it is checked
/// to lie inside a `width` by `height` picture.
pub(crate) fn square(
    width: u32,
    height: u32,
    crop: Option<AvatarCrop>,
) -> Result<Square, ApiError> {
    let side = width.min(height);
    let Some(crop) = crop else {
        return Ok(Square {
            x: (width - side) / 2,
            y: (height - side) / 2,
            size: side,
        });
    };
    let outside = || {
        ApiError::invalid_request("the square to keep must lie inside the picture")
            .with_param("field", "crop")
    };
    let (width_f, height_f) = (f64::from(width), f64::from(height));
    if ![crop.x, crop.y, crop.size]
        .iter()
        .all(|value| value.is_finite())
        || crop.size < 1.0
        || crop.x < -CROP_SLACK
        || crop.y < -CROP_SLACK
        || crop.x + crop.size > width_f + CROP_SLACK
        || crop.y + crop.size > height_f + CROP_SLACK
    {
        return Err(outside());
    }
    // Checked finite and within a 16384-pixel picture above, so these fit in u32.
    let size = (crop.size.round() as u32).clamp(1, side);
    let x = (crop.x.round().max(0.0) as u32).min(width - size);
    let y = (crop.y.round().max(0.0) as u32).min(height - size);
    Ok(Square { x, y, size })
}

/// 8-bit PNG, with an alpha channel only when some pixel is see-through; maximum
/// compression, as avatars travel in backups and account copies.
pub(crate) fn encode(picture: &DynamicImage) -> Result<Vec<u8>, ApiError> {
    let rgba = picture.to_rgba8();
    let is_opaque = rgba.pixels().all(|pixel| pixel.0[3] == u8::MAX);
    let mut png = Vec::new();
    let encoder =
        PngEncoder::new_with_quality(&mut png, CompressionType::Best, PngFilter::Adaptive);
    let written = if is_opaque {
        let rgb = DynamicImage::ImageRgba8(rgba).into_rgb8();
        encoder.write_image(
            rgb.as_raw(),
            rgb.width(),
            rgb.height(),
            image::ExtendedColorType::Rgb8,
        )
    } else {
        encoder.write_image(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            image::ExtendedColorType::Rgba8,
        )
    };
    written.map_err(|_| ApiError::internal("the picture could not be written as PNG"))?;
    Ok(png)
}

pub(crate) fn invalid(message: &str) -> ApiError {
    ApiError::new(ErrorCode::AvatarInvalid, message.to_owned()).with_param("field", "image")
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;

#[cfg(test)]
pub(crate) mod tests_support {
    use image::{ImageEncoder, ImageFormat, Rgba, RgbaImage};

    /// A colorful picture, so resampling and compression have something to do.
    pub(crate) fn photo_pixels(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            Rgba([
                (x * 255 / width.max(1)) as u8,
                (y * 255 / height.max(1)) as u8,
                ((x ^ y) & 0xff) as u8,
                255,
            ])
        })
    }

    pub(crate) fn photo(width: u32, height: u32) -> Vec<u8> {
        encoded(&photo_pixels(width, height), ImageFormat::Png)
    }

    pub(crate) fn encoded(picture: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut bytes = std::io::Cursor::new(Vec::new());
        match format {
            ImageFormat::Jpeg | ImageFormat::Gif => {
                image::DynamicImage::ImageRgba8(picture.clone())
                    .into_rgb8()
                    .write_to(&mut bytes, format)
            }
            _ => picture.write_to(&mut bytes, format),
        }
        .unwrap();
        bytes.into_inner()
    }

    /// A 1-pixel PNG whose header claims `width` by `height`.
    pub(crate) fn png_with_size(width: u32, height: u32) -> Vec<u8> {
        let mut png = encoded(&photo_pixels(1, 1), ImageFormat::Png);
        // Signature (8), IHDR length (4) and type (4), then width and height.
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = crc(b"IHDR", &png[16..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        png
    }

    /// A 1-pixel 16-bit RGBA PNG whose header claims `width` by `height`: 8 bytes a pixel.
    pub(crate) fn deep_png_with_size(width: u32, height: u32) -> Vec<u8> {
        let mut png = Vec::new();
        image::codecs::png::PngEncoder::new(&mut png)
            .write_image(&[0; 8], 1, 1, image::ExtendedColorType::Rgba16)
            .unwrap();
        png[16..20].copy_from_slice(&width.to_be_bytes());
        png[20..24].copy_from_slice(&height.to_be_bytes());
        let crc = crc(b"IHDR", &png[16..29]);
        png[29..33].copy_from_slice(&crc.to_be_bytes());
        png
    }

    pub(crate) fn crc(kind: &[u8], data: &[u8]) -> u32 {
        let mut crc = 0xffff_ffffu32;
        for byte in kind.iter().chain(data) {
            crc ^= u32::from(*byte);
            for _ in 0..8 {
                crc = if crc & 1 == 1 {
                    (crc >> 1) ^ 0xedb8_8320
                } else {
                    crc >> 1
                };
            }
        }
        !crc
    }
}
