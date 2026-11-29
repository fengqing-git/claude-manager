//! Pictures on their way to becoming the wallpaper. One protocol frame holds at most 16 MiB and a
//! picture may take 50 MiB, so it arrives in chunks (`wallpaper.beginUpload`, then
//! `wallpaper.uploadChunk` in order) and `wallpaper.set` takes it whole. Uploads live in memory
//! only, a few at a time, and one left idle is forgotten.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use cm_proto::{ApiError, MAX_WALLPAPER_INPUT_BYTES, WALLPAPER_CHUNK_BYTES};
use tokio::time::Instant;

use crate::avatar::picture::invalid;

/// Two windows may send a picture at once; a third send takes the place of the oldest.
const MAX_UPLOADS: usize = 2;
/// An upload nothing was sent to for this long was abandoned.
const IDLE: Duration = Duration::from_secs(60);

struct Upload {
    size: usize,
    bytes: Vec<u8>,
    touched: Instant,
}

#[derive(Default)]
pub(crate) struct Uploads(Mutex<HashMap<String, Upload>>);

fn unknown(upload: &str) -> ApiError {
    ApiError::not_found("upload", upload)
}

fn out_of_step(message: &str) -> ApiError {
    ApiError::invalid_request(message.to_owned()).with_param("field", "offset")
}

impl Uploads {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Upload>> {
        self.0.lock().unwrap_or_else(|poison| poison.into_inner())
    }

    /// Makes room for a picture of `size` bytes and names its upload.
    pub(crate) fn begin(&self, size: u32) -> Result<String, ApiError> {
        if size == 0 || u64::from(size) > MAX_WALLPAPER_INPUT_BYTES {
            return Err(invalid("the picture is empty or larger than 50 MB"));
        }
        let now = Instant::now();
        let mut uploads = self.lock();
        uploads.retain(|_, upload| now.duration_since(upload.touched) < IDLE);
        while uploads.len() >= MAX_UPLOADS {
            let Some(oldest) = uploads
                .iter()
                .min_by_key(|(_, upload)| upload.touched)
                .map(|(name, _)| name.clone())
            else {
                break;
            };
            uploads.remove(&oldest);
        }
        let name = uuid::Uuid::new_v4().simple().to_string();
        uploads.insert(
            name.clone(),
            Upload {
                size: size as usize,
                bytes: Vec::new(),
                touched: now,
            },
        );
        Ok(name)
    }

    /// Adds the next bytes of `upload`, which must start where the last ones ended. Blocking:
    /// the caller decoded them off the async threads.
    pub(crate) fn append(&self, upload: &str, offset: u32, data: &[u8]) -> Result<(), ApiError> {
        if data.is_empty() || data.len() as u64 > WALLPAPER_CHUNK_BYTES {
            return Err(ApiError::invalid_request("a chunk holds 1 byte to 4 MiB")
                .with_param("field", "data"));
        }
        let now = Instant::now();
        let mut uploads = self.lock();
        let entry = uploads
            .get_mut(upload)
            .filter(|entry| now.duration_since(entry.touched) < IDLE)
            .ok_or_else(|| unknown(upload))?;
        if offset as usize != entry.bytes.len() {
            return Err(out_of_step(
                "chunks must come in order, each where the last ended",
            ));
        }
        if entry.bytes.len() + data.len() > entry.size {
            return Err(out_of_step(
                "the chunks are larger than the picture announced",
            ));
        }
        if entry.bytes.capacity() == 0 {
            entry.bytes.reserve_exact(entry.size);
        }
        entry.bytes.extend_from_slice(data);
        entry.touched = now;
        Ok(())
    }

    /// The whole picture of `upload`, which is forgotten either way.
    pub(crate) fn finish(&self, upload: &str) -> Result<Vec<u8>, ApiError> {
        let now = Instant::now();
        let entry = self
            .lock()
            .remove(upload)
            .filter(|entry| now.duration_since(entry.touched) < IDLE)
            .ok_or_else(|| unknown(upload))?;
        if entry.bytes.len() != entry.size {
            return Err(out_of_step("the picture was not sent whole"));
        }
        Ok(entry.bytes)
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::ErrorCode;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn collects_a_picture_chunk_by_chunk() {
        let uploads = Uploads::default();
        let name = uploads.begin(6).unwrap();
        uploads.append(&name, 0, b"\x89PNG").unwrap();
        uploads.append(&name, 4, b"..").unwrap();
        assert_eq!(uploads.finish(&name).unwrap(), b"\x89PNG..");
        assert_eq!(uploads.finish(&name).unwrap_err().code, ErrorCode::NotFound);
    }

    #[tokio::test(start_paused = true)]
    async fn refuses_what_is_empty_too_large_out_of_order_or_unfinished() {
        let uploads = Uploads::default();
        assert_eq!(uploads.begin(0).unwrap_err().code, ErrorCode::AvatarInvalid);
        let over = u32::try_from(MAX_WALLPAPER_INPUT_BYTES + 1).unwrap();
        assert_eq!(
            uploads.begin(over).unwrap_err().code,
            ErrorCode::AvatarInvalid
        );
        let largest = u32::try_from(MAX_WALLPAPER_INPUT_BYTES).unwrap();
        assert!(uploads.begin(largest).is_ok());

        let name = uploads.begin(4).unwrap();
        let invalid = ErrorCode::InvalidRequest;
        assert_eq!(uploads.append(&name, 0, b"").unwrap_err().code, invalid);
        let big = vec![0; WALLPAPER_CHUNK_BYTES as usize + 1];
        assert_eq!(uploads.append(&name, 0, &big).unwrap_err().code, invalid);
        assert_eq!(uploads.append(&name, 1, b"a").unwrap_err().code, invalid);
        assert_eq!(
            uploads.append(&name, 0, b"abcde").unwrap_err().code,
            invalid
        );
        assert_eq!(
            uploads.append("nobody", 0, b"a").unwrap_err().code,
            ErrorCode::NotFound
        );
        uploads.append(&name, 0, b"ab").unwrap();
        assert_eq!(uploads.append(&name, 0, b"ab").unwrap_err().code, invalid);
        assert_eq!(uploads.finish(&name).unwrap_err().code, invalid);
        assert_eq!(uploads.finish(&name).unwrap_err().code, ErrorCode::NotFound);
    }

    #[tokio::test(start_paused = true)]
    async fn forgets_an_idle_upload_and_keeps_a_few_at_once() {
        let uploads = Uploads::default();
        let idle = uploads.begin(2).unwrap();
        tokio::time::advance(IDLE).await;
        assert_eq!(
            uploads.append(&idle, 0, b"a").unwrap_err().code,
            ErrorCode::NotFound
        );

        let first = uploads.begin(2).unwrap();
        tokio::time::advance(Duration::from_secs(1)).await;
        let second = uploads.begin(2).unwrap();
        tokio::time::advance(Duration::from_secs(1)).await;
        let third = uploads.begin(2).unwrap();
        assert_eq!(uploads.lock().len(), MAX_UPLOADS);
        assert_eq!(
            uploads.append(&first, 0, b"a").unwrap_err().code,
            ErrorCode::NotFound
        );
        uploads.append(&second, 0, b"ab").unwrap();
        uploads.append(&third, 0, b"cd").unwrap();
        assert_eq!(uploads.finish(&third).unwrap(), b"cd");
        assert_eq!(uploads.finish(&second).unwrap(), b"ab");
    }
}
