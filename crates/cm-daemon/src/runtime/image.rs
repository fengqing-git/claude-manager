//! Bounded image decoding before any bytes reach an account.

use std::fmt;
use std::io::{self, Cursor, Write};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bytes::Bytes;
use cm_proto::ApiError;
use image::codecs::png::{PngDecoder, PngEncoder};
use image::{ImageDecoder, ImageEncoder, Limits};
use tokio::sync::{Semaphore, SemaphorePermit};

pub(crate) const MAX_IMAGE_BYTES: usize = 8 * 1024 * 1024;
const MAX_EDGE: u32 = 8192;
const MAX_PIXELS: u64 = 16 * 1024 * 1024;
static DECODERS: Semaphore = Semaphore::const_new(4);

pub(crate) struct ImagePaste {
    pub(crate) id: u32,
    pub(crate) png: Bytes,
    _permit: SemaphorePermit<'static>,
}

impl fmt::Debug for ImagePaste {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("ImagePaste")
            .field("id", &self.id)
            .field("bytes", &self.png.len())
            .finish_non_exhaustive()
    }
}

pub(crate) async fn prepare(id: u32, encoded: String) -> Result<ImagePaste, ApiError> {
    if id == 0 || encoded.len() > MAX_IMAGE_BYTES.div_ceil(3) * 4 {
        return Err(invalid());
    }
    let permit = DECODERS
        .try_acquire()
        .map_err(|_| ApiError::invalid_request("another image is still being prepared"))?;
    tokio::task::spawn_blocking(move || {
        let png = decode(&encoded)?;
        Ok(ImagePaste {
            id,
            png,
            _permit: permit,
        })
    })
    .await
    .map_err(|_| ApiError::internal("image preparation did not finish"))?
}

fn decode(encoded: &str) -> Result<Bytes, ApiError> {
    let source = STANDARD.decode(encoded).map_err(|_| invalid())?;
    if source.len() > MAX_IMAGE_BYTES {
        return Err(invalid());
    }
    let mut decoder = PngDecoder::new(Cursor::new(source)).map_err(|_| invalid())?;
    let (width, height) = decoder.dimensions();
    if width == 0
        || height == 0
        || width > MAX_EDGE
        || height > MAX_EDGE
        || u64::from(width) * u64::from(height) > MAX_PIXELS
    {
        return Err(invalid());
    }
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_EDGE);
    limits.max_image_height = Some(MAX_EDGE);
    limits.max_alloc = Some(128 * 1024 * 1024);
    decoder.set_limits(limits).map_err(|_| invalid())?;
    let color = decoder.color_type();
    let size = usize::try_from(decoder.total_bytes()).map_err(|_| invalid())?;
    if size > 128 * 1024 * 1024 {
        return Err(invalid());
    }
    let mut pixels = vec![0; size];
    decoder.read_image(&mut pixels).map_err(|_| invalid())?;
    // Re-encode only pixels, discarding untrusted ancillary metadata and trailing bytes.
    let mut png = Encoded(Vec::new());
    PngEncoder::new(&mut png)
        .write_image(&pixels, width, height, color.into())
        .map_err(|_| invalid())?;
    Ok(Bytes::from(png.0))
}

struct Encoded(Vec<u8>);

impl Write for Encoded {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if self.0.len().saturating_add(bytes.len()) > MAX_IMAGE_BYTES {
            return Err(io::Error::other("encoded image is too large"));
        }
        self.0.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn invalid() -> ApiError {
    ApiError::invalid_request("paste a valid PNG up to 8 MiB and 16 megapixels")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png() -> Vec<u8> {
        let mut png = Vec::new();
        PngEncoder::new(&mut png)
            .write_image(&[0, 255, 0, 255], 1, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        png
    }

    #[tokio::test]
    async fn accepts_real_png_and_never_debugs_its_contents() {
        let encoded = STANDARD.encode(png());
        let image = prepare(1, encoded.clone()).await.unwrap();
        assert!(image.png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(!format!("{image:?}").contains(&encoded));
    }

    #[tokio::test]
    async fn rejects_wrong_formats_truncation_and_zero_ids() {
        for bytes in [b"GIF89a".as_slice(), b"\x89PNG\r\n\x1a\n", &png()[..20]] {
            assert!(prepare(1, STANDARD.encode(bytes)).await.is_err());
        }
        assert!(prepare(0, STANDARD.encode(png())).await.is_err());
        assert!(
            prepare(1, "a".repeat(MAX_IMAGE_BYTES.div_ceil(3) * 4 + 1))
                .await
                .is_err()
        );
    }

    #[test]
    fn rejects_huge_dimensions_before_allocating_pixels() {
        let mut bytes = Vec::new();
        PngEncoder::new(&mut bytes)
            .write_image(
                &vec![0; (MAX_EDGE as usize + 1) * 4],
                MAX_EDGE + 1,
                1,
                image::ExtendedColorType::Rgba8,
            )
            .unwrap();
        assert!(decode(&STANDARD.encode(bytes)).is_err());
    }
}
