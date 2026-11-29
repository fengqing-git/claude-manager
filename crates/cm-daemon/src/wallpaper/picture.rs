//! Turns a picture the user chose into the app's wallpaper: decoded within limits, turned
//! upright, at most [`WALLPAPER_MAX_EDGE`] across and written again as a plain JPEG, so
//! nothing the original carried (location, camera, comments, color profile) is kept.

use std::io::Cursor;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::{ApiError, MAX_WALLPAPER_INPUT_BYTES, WALLPAPER_MAX_EDGE, Wallpaper};
use image::codecs::jpeg::{JpegDecoder, JpegEncoder};
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageFormat, Rgb, RgbImage};
use tokio::sync::Semaphore;

use super::file::MAX_STORED_BYTES;
use crate::avatar::picture::{decode, invalid, version_of};
use crate::errors::internal;
use crate::image_decode::{self, Bounds};

/// Tried in turn while the JPEG is larger than it may be kept, at each size.
const QUALITIES: [u8; 3] = [90, 80, 70];
/// How many times a picture too detailed to keep is made smaller, each time by [`SHRINK`].
const MAX_SHRINKS: u32 = 4;
const SHRINK: (u64, u64) = (3, 4);
/// A scaled-down copy for a window is shown once and never kept.
const SHOWN_QUALITY: u8 = 88;
/// A decoded picture can take hundreds of megabytes: one at a time.
static WORKERS: Semaphore = Semaphore::const_new(1);

/// A wallpaper JPEG: kept, about to be, or scaled down from the kept one for a window, whose
/// version it then still names.
pub(crate) struct Picture {
    pub(crate) jpeg: Vec<u8>,
    pub(crate) version: String,
    pub(crate) width: u32,
    pub(crate) height: u32,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Picture")
            .field("version", &self.version)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.jpeg.len())
            .finish()
    }
}

impl Picture {
    /// Blocking: the picture is encoded again as base64.
    pub(crate) fn into_wallpaper(self) -> Wallpaper {
        Wallpaper {
            data_url: format!("data:image/jpeg;base64,{}", STANDARD.encode(&self.jpeg)),
            version: self.version,
            width: self.width,
            height: self.height,
        }
    }
}

/// A whole picture as a wallpaper, off the async threads, one at a time.
pub(crate) async fn prepare(bytes: Vec<u8>) -> Result<Picture, ApiError> {
    let _permit = WORKERS
        .acquire()
        .await
        .map_err(|_| ApiError::internal("picture preparation stopped"))?;
    tokio::task::spawn_blocking(move || normalize(&bytes))
        .await
        .map_err(|_| ApiError::internal("picture preparation did not finish"))?
}

/// Blocking.
fn normalize(bytes: &[u8]) -> Result<Picture, ApiError> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_WALLPAPER_INPUT_BYTES {
        return Err(invalid("the picture is empty or larger than 50 MB"));
    }
    let picture = DynamicImage::ImageRgb8(flatten(decode(bytes)?));
    let picture = fit_within(picture, WALLPAPER_MAX_EDGE, FilterType::Lanczos3).into_rgb8();
    encode_within(picture, MAX_STORED_BYTES)
}

/// The kept wallpaper as read back, sized from its header alone; `None` when that can't be
/// read. Blocking.
pub(crate) fn kept(jpeg: Vec<u8>) -> Option<Picture> {
    let (width, height) = match JpegDecoder::new(Cursor::new(jpeg.as_slice())) {
        Ok(decoder) => decoder.dimensions(),
        Err(error) => {
            tracing::warn!(%error, "the wallpaper can't be read; it is ignored");
            return None;
        }
    };
    Some(Picture {
        version: version_of(&jpeg),
        jpeg,
        width,
        height,
    })
}

/// The kept picture as a window asked for it: scaled down when it is larger than `max_edge`,
/// as it is otherwise. `None` when it can't be read.
pub(crate) async fn shown(
    kept: Picture,
    max_edge: Option<u32>,
) -> Result<Option<Picture>, ApiError> {
    let Some(edge) = max_edge.filter(|edge| kept.width.max(kept.height) > *edge) else {
        return Ok(Some(kept));
    };
    let _permit = WORKERS
        .acquire()
        .await
        .map_err(|_| ApiError::internal("picture scaling stopped"))?;
    tokio::task::spawn_blocking(move || scale_down(kept, edge))
        .await
        .map_err(|_| ApiError::internal("picture scaling did not finish"))?
}

/// Blocking.
fn scale_down(kept: Picture, edge: u32) -> Result<Option<Picture>, ApiError> {
    let picture = match image_decode::decode(&kept.jpeg, ImageFormat::Jpeg, Bounds::PHOTO) {
        Ok(picture) => picture,
        Err(refused) => {
            tracing::warn!(error = %refused, "the wallpaper can't be read; it is ignored");
            return Ok(None);
        }
    };
    let scaled = fit_within(picture, edge, FilterType::Lanczos3).into_rgb8();
    Ok(Some(Picture {
        jpeg: jpeg(&scaled, SHOWN_QUALITY)?,
        version: kept.version,
        width: scaled.width(),
        height: scaled.height(),
    }))
}

/// Opaque 8-bit pixels: see-through ones are laid over black.
fn flatten(picture: DynamicImage) -> RgbImage {
    if !picture.color().has_alpha() {
        return picture.into_rgb8();
    }
    let rgba = picture.into_rgba8();
    let mut rgb = RgbImage::new(rgba.width(), rgba.height());
    for (flat, pixel) in rgb.pixels_mut().zip(rgba.pixels()) {
        let [red, green, blue, alpha] = pixel.0;
        // At most 255 * 255 / 255, so it fits in a byte.
        let over_black = |channel: u8| ((u16::from(channel) * u16::from(alpha) + 127) / 255) as u8;
        *flat = Rgb([over_black(red), over_black(green), over_black(blue)]);
    }
    rgb
}

/// `width` by `height` in the same shape with its longest edge at most `edge`.
fn fitted(width: u32, height: u32, edge: u32) -> (u32, u32) {
    let long = width.max(height);
    if long <= edge {
        return (width, height);
    }
    let (edge, long) = (u64::from(edge), u64::from(long));
    // At most `edge`, so it fits in a u32.
    let scale = |side: u32| ((u64::from(side) * edge + long / 2) / long).max(1) as u32;
    (scale(width), scale(height))
}

/// `picture` with its longest edge at most `edge`: first shrunk quickly to about twice that
/// when it is far larger, then finely.
fn fit_within(picture: DynamicImage, edge: u32, filter: FilterType) -> DynamicImage {
    let (width, height) = fitted(picture.width(), picture.height(), edge);
    if (width, height) == (picture.width(), picture.height()) {
        return picture;
    }
    // Well above the size wanted, averaging each area looks the same and needs no large
    // buffer: Lanczos would hold the whole width at the new height in floats, hundreds of
    // megabytes for an 8K picture.
    if u64::from(picture.width().max(picture.height())) * 4 > u64::from(edge) * 5 {
        return picture.thumbnail_exact(width, height);
    }
    picture.resize_exact(width, height, filter)
}

/// The picture as a JPEG of at most `limit` bytes: at lower quality, then smaller, while fine
/// detail keeps it larger.
fn encode_within(mut picture: RgbImage, limit: usize) -> Result<Picture, ApiError> {
    for shrink in 0..=MAX_SHRINKS {
        if shrink > 0 {
            let smaller = |side: u32| (u64::from(side) * SHRINK.0 / SHRINK.1).max(1) as u32;
            let (width, height) = (smaller(picture.width()), smaller(picture.height()));
            picture = image::imageops::resize(&picture, width, height, FilterType::Lanczos3);
        }
        for quality in QUALITIES {
            let jpeg = jpeg(&picture, quality)?;
            if jpeg.len() <= limit {
                return Ok(Picture {
                    version: version_of(&jpeg),
                    jpeg,
                    width: picture.width(),
                    height: picture.height(),
                });
            }
        }
    }
    Err(invalid("the picture has too much detail to keep"))
}

/// Baseline JPEG with no metadata but the JFIF header.
fn jpeg(picture: &RgbImage, quality: u8) -> Result<Vec<u8>, ApiError> {
    let mut jpeg = Vec::new();
    JpegEncoder::new_with_quality(&mut jpeg, quality)
        .encode_image(picture)
        .map_err(|error| internal("the picture could not be written as JPEG", &error))?;
    Ok(jpeg)
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
