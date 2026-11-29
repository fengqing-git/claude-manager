//! Screenshots attached to a report: decoded within limits and written again as plain PNG, so
//! nothing the original carried (location, camera, editing history) goes along. The app hands
//! over PNG or JPEG; Claude's own reports may also carry WebP and GIF (the first frame).

use std::io::Cursor;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::ApiError;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use tokio::sync::Semaphore;

/// The largest image accepted as given.
pub(super) const MAX_INPUT_BYTES: u64 = 12 * 1024 * 1024;
/// Longer edges are scaled down to this: still sharp text, a fraction of the size.
const MAX_EDGE: u32 = 3840;
const MAX_DECODED_EDGE: u32 = 16_384;
const MAX_ALLOC: u64 = 512 * 1024 * 1024;
/// Checked before decoding: the decoder's own limits only apply through `decode()`, so a tiny
/// file that claims a huge picture would allocate its whole size first. 8K screens fit.
const MAX_PIXELS: u64 = 48_000_000;
const MAX_DECODED_BYTES: u64 = 256 * 1024 * 1024;
const THUMBNAIL_WIDTH: u32 = 320;
const THUMBNAIL_HEIGHT: u32 = 200;
/// Previews of sent screenshots in the app: enough to read, a fraction of the PNG.
const PREVIEW_EDGE: u32 = 1600;
const PREVIEW_QUALITY: u8 = 82;
static WORKERS: Semaphore = Semaphore::const_new(2);

pub(super) struct Prepared {
    pub(super) png: Vec<u8>,
    pub(super) width: u32,
    pub(super) height: u32,
    /// A `data:` URL.
    pub(super) thumbnail: String,
}

impl std::fmt::Debug for Prepared {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Prepared")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.png.len())
            .finish_non_exhaustive()
    }
}

/// Which pictures are taken as they are given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Accepted {
    /// PNG and JPEG: the app converts anything else first.
    PngOrJpeg,
    /// Also WebP and GIF, from Claude's own reports.
    Screenshots,
}

impl Accepted {
    fn takes(self, format: ImageFormat) -> bool {
        match format {
            ImageFormat::Png | ImageFormat::Jpeg => true,
            ImageFormat::WebP | ImageFormat::Gif => self == Self::Screenshots,
            _ => false,
        }
    }
}

pub(super) async fn prepare(bytes: Vec<u8>) -> Result<Prepared, ApiError> {
    prepare_as(bytes, Accepted::PngOrJpeg).await
}

pub(super) async fn prepare_as(bytes: Vec<u8>, accepted: Accepted) -> Result<Prepared, ApiError> {
    let _permit = WORKERS
        .acquire()
        .await
        .map_err(|_| ApiError::internal("image preparation stopped"))?;
    tokio::task::spawn_blocking(move || reencode(&bytes, accepted))
        .await
        .map_err(|_| ApiError::internal("image preparation did not finish"))?
}

/// A JPEG of `png` (one this module wrote) at most [`PREVIEW_EDGE`] across. Blocking.
pub(super) fn preview(png: &[u8]) -> Result<Vec<u8>, ApiError> {
    let failed = || ApiError::internal("the image preview could not be made");
    let mut reader = ImageReader::with_format(Cursor::new(png), ImageFormat::Png);
    reader.limits(limits());
    let mut picture = reader.decode().map_err(|_| failed())?;
    if picture.width().max(picture.height()) > PREVIEW_EDGE {
        picture = picture.resize(
            PREVIEW_EDGE,
            PREVIEW_EDGE,
            image::imageops::FilterType::Triangle,
        );
    }
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, PREVIEW_QUALITY)
        .encode_image(&picture.to_rgb8())
        .map_err(|_| failed())?;
    Ok(jpeg)
}

fn limits() -> Limits {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODED_EDGE);
    limits.max_image_height = Some(MAX_DECODED_EDGE);
    limits.max_alloc = Some(MAX_ALLOC);
    limits
}

fn reencode(bytes: &[u8], accepted: Accepted) -> Result<Prepared, ApiError> {
    if bytes.is_empty() || bytes.len() as u64 > MAX_INPUT_BYTES {
        return Err(invalid());
    }
    let format = match image::guess_format(bytes) {
        Ok(format) if accepted.takes(format) => format,
        _ => return Err(invalid()),
    };
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits());
    let mut decoder = reader.into_decoder().map_err(|_| invalid())?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > MAX_PIXELS
        || decoder.total_bytes() > MAX_DECODED_BYTES
    {
        return Err(too_large());
    }
    let orientation = decoder.orientation().map_err(|_| invalid())?;
    let mut picture = DynamicImage::from_decoder(decoder).map_err(|_| invalid())?;
    picture.apply_orientation(orientation);
    if picture.width() == 0 || picture.height() == 0 {
        return Err(invalid());
    }
    if picture.width().max(picture.height()) > MAX_EDGE {
        picture = picture.resize(MAX_EDGE, MAX_EDGE, image::imageops::FilterType::Triangle);
    }
    let png = encode(&picture)?;
    let thumbnail = encode(&picture.thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT))?;
    Ok(Prepared {
        width: picture.width(),
        height: picture.height(),
        png,
        thumbnail: format!("data:image/png;base64,{}", STANDARD.encode(thumbnail)),
    })
}

fn encode(picture: &DynamicImage) -> Result<Vec<u8>, ApiError> {
    let mut png = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .map_err(|_| ApiError::internal("the image could not be written as PNG"))?;
    Ok(png)
}

fn too_large() -> ApiError {
    ApiError::invalid_request("the picture has more pixels than a report takes")
        .with_param("field", "image")
}

fn invalid() -> ApiError {
    ApiError::invalid_request("the image is not a picture this app can read")
        .with_param("field", "image")
}

#[cfg(test)]
mod tests {
    use image::{ImageEncoder, Rgba, RgbaImage};

    use super::*;

    fn png(width: u32, height: u32, extra_chunk: bool) -> Vec<u8> {
        let picture = RgbaImage::from_pixel(width, height, Rgba([10, 20, 30, 255]));
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(
                picture.as_raw(),
                width,
                height,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        if extra_chunk {
            // A tEXt chunk before IEND, as editors add (the CRC is not checked by decoders here
            // but the chunk is never copied, which is what matters).
            let iend = bytes.len() - 12;
            let mut chunk = Vec::new();
            let data = b"Comment\0taken at 1 Secret Street";
            chunk.extend_from_slice(&(data.len() as u32).to_be_bytes());
            chunk.extend_from_slice(b"tEXt");
            chunk.extend_from_slice(data);
            let crc = crc(b"tEXt", data);
            chunk.extend_from_slice(&crc.to_be_bytes());
            bytes.splice(iend..iend, chunk);
        }
        bytes
    }

    fn crc(kind: &[u8], data: &[u8]) -> u32 {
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

    #[test]
    fn writes_plain_png_without_metadata() {
        let prepared = reencode(&png(40, 30, true), Accepted::PngOrJpeg).unwrap();
        assert_eq!((prepared.width, prepared.height), (40, 30));
        assert!(prepared.png.starts_with(b"\x89PNG"));
        assert!(!prepared.png.windows(6).any(|window| window == b"Secret"));
        assert!(prepared.thumbnail.starts_with("data:image/png;base64,"));
    }

    #[test]
    fn scales_down_huge_screenshots() {
        let prepared = reencode(&png(MAX_EDGE * 2, 100, false), Accepted::PngOrJpeg).unwrap();
        assert_eq!(prepared.width, MAX_EDGE);
        assert_eq!(prepared.height, 50);
    }

    #[test]
    fn refuses_what_is_not_a_picture() {
        assert!(reencode(b"GIF89a....", Accepted::PngOrJpeg).is_err());
        assert!(reencode(b"GIF89a....", Accepted::Screenshots).is_err());
        assert!(reencode(b"\x89PNG\r\n\x1a\nbroken", Accepted::Screenshots).is_err());
        assert!(reencode(&[], Accepted::Screenshots).is_err());
        assert!(reencode(b"%PDF-1.7 not a picture", Accepted::Screenshots).is_err());
    }

    fn encoded(format: ImageFormat) -> Vec<u8> {
        let picture = DynamicImage::ImageRgba8(RgbaImage::from_pixel(48, 20, Rgba([1, 2, 3, 255])));
        let mut bytes = Vec::new();
        picture
            .write_to(&mut Cursor::new(&mut bytes), format)
            .unwrap();
        bytes
    }

    #[test]
    fn screenshots_may_also_be_webp_or_gif() {
        for format in [ImageFormat::WebP, ImageFormat::Gif] {
            let bytes = encoded(format);
            assert!(reencode(&bytes, Accepted::PngOrJpeg).is_err(), "{format:?}");
            let prepared = reencode(&bytes, Accepted::Screenshots).unwrap();
            assert_eq!((prepared.width, prepared.height), (48, 20));
            assert!(prepared.png.starts_with(b"\x89PNG"));
        }
    }

    /// A few hundred bytes claiming a 16384 × 16384 RGBA16 picture (2 GiB decoded).
    fn huge_claim() -> Vec<u8> {
        let mut bytes = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8; 4], data: &[u8]| {
            bytes.extend_from_slice(&(data.len() as u32).to_be_bytes());
            bytes.extend_from_slice(kind);
            bytes.extend_from_slice(data);
            bytes.extend_from_slice(&crc(kind, data).to_be_bytes());
        };
        let mut header = Vec::new();
        header.extend_from_slice(&16_384u32.to_be_bytes());
        header.extend_from_slice(&16_384u32.to_be_bytes());
        header.extend_from_slice(&[16, 6, 0, 0, 0]);
        chunk(b"IHDR", &header);
        chunk(b"IDAT", &[0x78, 0x9c, 0x63, 0x60, 0x00, 0x00]);
        chunk(b"IEND", &[]);
        bytes
    }

    #[test]
    fn refuses_a_small_file_claiming_a_huge_picture_before_decoding() {
        let bytes = huge_claim();
        assert!(bytes.len() < 200);
        for accepted in [Accepted::PngOrJpeg, Accepted::Screenshots] {
            let error = reencode(&bytes, accepted).unwrap_err();
            assert_eq!(
                error.message,
                "the picture has more pixels than a report takes"
            );
        }
    }

    #[test]
    fn previews_are_small_jpegs() {
        let prepared = reencode(&png(3000, 1500, false), Accepted::PngOrJpeg).unwrap();
        let jpeg = preview(&prepared.png).unwrap();
        assert_eq!(image::guess_format(&jpeg).unwrap(), ImageFormat::Jpeg);
        let picture = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((picture.width(), picture.height()), (1600, 800));
    }
}
