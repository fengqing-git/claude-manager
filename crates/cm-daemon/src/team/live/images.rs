//! Images the user sends a helper (`team.addImage`): checked, made safe to pass on, and held a
//! while until `team.steer` takes them. PNG and JPEG are decoded within limits and written
//! again without their metadata, scaled to what Claude reads well and small enough to travel
//! inline; GIF and WebP (which this daemon does not decode) pass as they are.

use std::io::Cursor;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::{ApiError, MAX_STEER_IMAGE_BYTES, TeamImage};
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageFormat};
use tokio::sync::Semaphore;
use tokio::time::Instant;

use crate::image_decode::{self, Bounds, Refused};

/// Largest image sent inside a message: its base64 stays under the 5 MB Claude accepts.
pub(in crate::team) const MAX_INLINE_BYTES: usize = 3_750_000;
/// Longer edges are scaled down to this.
const MAX_EDGE: u32 = 2000;
const THUMBNAIL_WIDTH: u32 = 320;
const THUMBNAIL_HEIGHT: u32 = 200;
/// How long an image waits for its message.
const KEPT_FOR: Duration = Duration::from_secs(30 * 60);
const MAX_HELD_PER_JOB: usize = 10;
const MAX_HELD_BYTES: usize = 64 * 1024 * 1024;
static WORKERS: Semaphore = Semaphore::const_new(2);

/// An image ready to send.
#[derive(Clone)]
pub(in crate::team) struct Image {
    pub(in crate::team) media_type: &'static str,
    pub(in crate::team) extension: &'static str,
    pub(in crate::team) bytes: Arc<Vec<u8>>,
    pub(in crate::team) view: TeamImage,
}

impl std::fmt::Debug for Image {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Image")
            .field("media_type", &self.media_type)
            .field("bytes", &self.bytes.len())
            .finish_non_exhaustive()
    }
}

impl Image {
    pub(in crate::team) fn base64(&self) -> String {
        STANDARD.encode(self.bytes.as_slice())
    }
}

/// Images waiting for their message, by the task they were added to.
#[derive(Default)]
pub(in crate::team) struct Held {
    images: Mutex<Vec<HeldImage>>,
}

struct HeldImage {
    id: String,
    job: String,
    at: Instant,
    image: Image,
}

impl Held {
    pub(in crate::team) fn hold(&self, job: &str, image: Image) -> String {
        let id = super::token("i");
        self.insert(&id, job, image);
        id
    }

    /// Holds images taken for a message again, under the same ids: the message did not go.
    pub(in crate::team) fn put_back(&self, job: &str, ids: &[String], images: Vec<Image>) {
        for (id, image) in ids.iter().zip(images) {
            self.insert(id, job, image);
        }
    }

    fn insert(&self, id: &str, job: &str, image: Image) {
        let mut images = self.images.lock().unwrap_or_else(PoisonError::into_inner);
        images.retain(|held| held.at.elapsed() < KEPT_FOR);
        // The oldest of the task's, then of all, make room.
        while images.iter().filter(|held| held.job == job).count() >= MAX_HELD_PER_JOB {
            if let Some(at) = images.iter().position(|held| held.job == job) {
                images.remove(at);
            }
        }
        while !images.is_empty()
            && images
                .iter()
                .map(|held| held.image.bytes.len())
                .sum::<usize>()
                + image.bytes.len()
                > MAX_HELD_BYTES
        {
            images.remove(0);
        }
        images.push(HeldImage {
            id: id.to_owned(),
            job: job.to_owned(),
            at: Instant::now(),
            image,
        });
    }

    /// Drops a task's images.
    pub(in crate::team) fn forget(&self, job: &str) {
        self.images
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|held| held.job != job);
    }

    /// The images for a message, in order, taken out; none unless all are there.
    pub(in crate::team) fn take(&self, job: &str, ids: &[String]) -> Result<Vec<Image>, String> {
        let mut images = self.images.lock().unwrap_or_else(PoisonError::into_inner);
        images.retain(|held| held.at.elapsed() < KEPT_FOR);
        let mut positions = Vec::with_capacity(ids.len());
        for id in ids {
            let at = images
                .iter()
                .position(|held| &held.id == id && held.job == job)
                .ok_or("an image is no longer there; attach it again")?;
            if positions.contains(&at) {
                return Err("the same image is attached twice".into());
            }
            positions.push(at);
        }
        let taken = positions
            .iter()
            .map(|at| images[*at].image.clone())
            .collect();
        let mut sorted = positions;
        sorted.sort_unstable();
        for at in sorted.into_iter().rev() {
            images.remove(at);
        }
        Ok(taken)
    }
}

/// Checks and prepares base64 the app read from an image.
pub(in crate::team) async fn prepare(data: &str) -> Result<Image, ApiError> {
    let data = data
        .split_once(";base64,")
        .filter(|(head, _)| head.starts_with("data:"))
        .map_or(data, |(_, rest)| rest);
    if data.len() > MAX_STEER_IMAGE_BYTES.div_ceil(3) * 4 + 4 {
        return Err(too_large());
    }
    let bytes = STANDARD
        .decode(data.trim())
        .map_err(|_| invalid("the image is not base64"))?;
    if bytes.is_empty() {
        return Err(invalid("the image is empty"));
    }
    if bytes.len() > MAX_STEER_IMAGE_BYTES {
        return Err(too_large());
    }
    let _permit = WORKERS
        .acquire()
        .await
        .map_err(|_| ApiError::internal("image preparation stopped"))?;
    tokio::task::spawn_blocking(move || prepare_blocking(bytes))
        .await
        .map_err(|_| ApiError::internal("image preparation did not finish"))?
}

fn prepare_blocking(bytes: Vec<u8>) -> Result<Image, ApiError> {
    match image::guess_format(&bytes) {
        Ok(format @ (ImageFormat::Png | ImageFormat::Jpeg)) => reencode(&bytes, format),
        Ok(ImageFormat::Gif) => Ok(as_given(bytes, "image/gif", "gif")),
        Ok(ImageFormat::WebP) => Ok(as_given(bytes, "image/webp", "webp")),
        _ => Err(invalid("the image is not a PNG, JPEG, GIF or WebP picture")),
    }
}

fn as_given(bytes: Vec<u8>, media_type: &'static str, extension: &'static str) -> Image {
    Image {
        media_type,
        extension,
        bytes: Arc::new(bytes),
        view: TeamImage {
            media_type: media_type.to_owned(),
            width: None,
            height: None,
            thumbnail: None,
        },
    }
}

fn reencode(bytes: &[u8], format: ImageFormat) -> Result<Image, ApiError> {
    let mut picture =
        image_decode::decode(bytes, format, Bounds::PHOTO).map_err(|refused| match refused {
            Refused::TooLarge => invalid("the image is empty or has too many pixels"),
            Refused::Unreadable => invalid("the image could not be read"),
        })?;
    if picture.width().max(picture.height()) > MAX_EDGE {
        picture = picture.resize(MAX_EDGE, MAX_EDGE, image::imageops::FilterType::Triangle);
    }
    let mut encoded = png(&picture)?;
    let (mut media_type, mut extension) = ("image/png", "png");
    if encoded.len() > MAX_INLINE_BYTES {
        encoded = jpeg(&picture)?;
        (media_type, extension) = ("image/jpeg", "jpg");
    }
    let thumbnail = png(&picture.thumbnail(THUMBNAIL_WIDTH, THUMBNAIL_HEIGHT))?;
    Ok(Image {
        media_type,
        extension,
        bytes: Arc::new(encoded),
        view: TeamImage {
            media_type: media_type.to_owned(),
            width: Some(picture.width()),
            height: Some(picture.height()),
            thumbnail: Some(format!(
                "data:image/png;base64,{}",
                STANDARD.encode(thumbnail)
            )),
        },
    })
}

fn png(picture: &DynamicImage) -> Result<Vec<u8>, ApiError> {
    let mut encoded = Vec::new();
    picture
        .write_to(&mut Cursor::new(&mut encoded), ImageFormat::Png)
        .map_err(|_| ApiError::internal("the image could not be written as PNG"))?;
    Ok(encoded)
}

fn jpeg(picture: &DynamicImage) -> Result<Vec<u8>, ApiError> {
    let mut encoded = Vec::new();
    JpegEncoder::new_with_quality(&mut encoded, 85)
        .encode_image(&picture.to_rgb8())
        .map_err(|_| ApiError::internal("the image could not be written as JPEG"))?;
    Ok(encoded)
}

fn invalid(reason: &str) -> ApiError {
    ApiError::invalid_request(reason).with_param("field", "data")
}

fn too_large() -> ApiError {
    invalid("the image is larger than 8 MiB")
}

#[cfg(test)]
mod tests {
    use image::{ImageEncoder, Rgba, RgbaImage};

    use super::*;

    fn png_of(width: u32, height: u32) -> Vec<u8> {
        let picture = RgbaImage::from_fn(width, height, |x, y| {
            Rgba([(x % 256) as u8, (y % 256) as u8, ((x * y) % 256) as u8, 255])
        });
        let mut bytes = Vec::new();
        image::codecs::png::PngEncoder::new(&mut bytes)
            .write_image(&picture, width, height, image::ExtendedColorType::Rgba8)
            .unwrap();
        bytes
    }

    #[tokio::test]
    async fn pictures_are_written_again_scaled_with_a_thumbnail() {
        let image = prepare(&STANDARD.encode(png_of(3000, 1000))).await.unwrap();
        assert_eq!(image.view.width, Some(2000));
        assert_eq!(image.view.height, Some(667));
        assert!(image.bytes.len() <= MAX_INLINE_BYTES);
        assert!(
            image
                .view
                .thumbnail
                .as_deref()
                .unwrap()
                .starts_with("data:image/png;base64,")
        );
        let small = prepare(&format!(
            "data:image/png;base64,{}",
            STANDARD.encode(png_of(4, 4))
        ))
        .await
        .unwrap();
        assert_eq!(small.media_type, "image/png");
    }

    #[tokio::test]
    async fn refuses_what_is_not_a_picture_or_too_large() {
        assert!(prepare(&STANDARD.encode(b"not a picture")).await.is_err());
        assert!(prepare("%%%").await.is_err());
        let huge = STANDARD.encode(vec![0_u8; MAX_STEER_IMAGE_BYTES + 1]);
        assert!(prepare(&huge).await.is_err());
        let gif = prepare(&STANDARD.encode(b"GIF89a\x01\x00\x01\x00\x00\x00\x00;"))
            .await
            .unwrap();
        assert_eq!(gif.media_type, "image/gif");
        assert!(gif.view.thumbnail.is_none());
    }

    #[tokio::test]
    async fn a_small_file_claiming_a_huge_canvas_is_refused() {
        let bomb = crate::avatar::picture::tests_support::deep_png_with_size(16_384, 16_384);
        let refused = prepare(&STANDARD.encode(bomb)).await.unwrap_err();
        assert_eq!(refused.param("field"), Some("data"));
        assert!(refused.message.contains("too many pixels"), "{refused:?}");
    }

    #[test]
    fn held_images_go_with_their_message_and_only_for_their_task() {
        let held = Held::default();
        let image = as_given(vec![1, 2, 3], "image/gif", "gif");
        let first = held.hold("t1", image.clone());
        let second = held.hold("t1", image.clone());
        assert!(held.take("t2", std::slice::from_ref(&first)).is_err());
        assert!(held.take("t1", &[first.clone(), first.clone()]).is_err());
        assert_eq!(held.take("t1", &[second, first.clone()]).unwrap().len(), 2);
        assert!(
            held.take("t1", std::slice::from_ref(&first)).is_err(),
            "taken once"
        );
        held.put_back("t1", std::slice::from_ref(&first), vec![image.clone()]);
        assert_eq!(
            held.take("t1", std::slice::from_ref(&first)).unwrap().len(),
            1,
            "a message that did not go leaves its images"
        );
        for _ in 0..MAX_HELD_PER_JOB + 3 {
            held.hold("t1", image.clone());
        }
        assert_eq!(held.images.lock().unwrap().len(), MAX_HELD_PER_JOB);
    }
}
