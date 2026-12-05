//! `chat.addFile`: a file for a message, whole or part by part, held in memory only until it is
//! whole; the caller then writes it into the account's Linux. An upload nobody goes on with is
//! forgotten ten minutes after its last part. Neither names nor contents are logged.

mod name;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::chat::InstanceId;
use cm_proto::chat::limits::base64_len;
use cm_proto::{AddChatFile, ApiError, ErrorCode, MAX_CHAT_FILE_BYTES};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use name::safe_name;

const LIFETIME: Duration = Duration::from_secs(10 * 60);
/// Files arriving or being written at once, of all accounts together.
const MAX_FILES: usize = 20;
/// Their bytes, as each one's first part declares them.
const MAX_BYTES: usize = 256 * 1024 * 1024;

pub(crate) struct Files {
    /// Those still arriving, by id.
    uploads: Mutex<HashMap<String, Upload>>,
    files: Arc<Semaphore>,
    bytes: Arc<Semaphore>,
}

struct Upload {
    instance: InstanceId,
    total: usize,
    file: WholeFile,
    at: Instant,
}

/// A file's share of the limits, given back when it is dropped.
pub(crate) struct Room {
    _file: OwnedSemaphorePermit,
    _bytes: OwnedSemaphorePermit,
}

/// A file to write.
pub(crate) struct WholeFile {
    /// What the app was told, and the folder the file gets: 32 hex digits, never used before.
    pub(crate) id: String,
    /// Safe in Linux and after `@`.
    pub(crate) name: String,
    pub(crate) content: Vec<u8>,
    /// To be kept until the file is written.
    pub(crate) room: Room,
}

/// What a request's bytes made of its file.
pub(crate) enum Added {
    /// Its part from `next` is to come.
    More {
        id: String,
        next: u32,
    },
    Whole(WholeFile),
}

impl Default for Files {
    fn default() -> Self {
        Self {
            uploads: Mutex::default(),
            files: Arc::new(Semaphore::new(MAX_FILES)),
            bytes: Arc::new(Semaphore::new(MAX_BYTES)),
        }
    }
}

fn too_large() -> ApiError {
    ApiError::invalid_request("the file is larger than 30 MiB")
        .with_param("reason", "tooLarge")
        .with_param("limit", MAX_CHAT_FILE_BYTES)
}

fn wrong_part(message: &str) -> ApiError {
    ApiError::invalid_request(message).with_param("reason", "partOrder")
}

/// Whether `length` bytes said to start at `offset` are the next part of a file of `total`
/// bytes, `received` of which are here.
fn check_part(
    received: usize,
    offset: Option<u32>,
    length: usize,
    total: usize,
) -> Result<(), ApiError> {
    if offset.unwrap_or(0) as usize != received {
        return Err(wrong_part("the part is not the next one").with_param("next", received));
    }
    // An empty part would get nowhere; only an empty file has one.
    if length > total - received || (length == 0 && total > 0) {
        return Err(wrong_part("the part does not fit the file"));
    }
    Ok(())
}

/// Forgets the uploads left for [`LIFETIME`], which gives back their room.
fn forget_left(uploads: &mut HashMap<String, Upload>, now: Instant) {
    uploads.retain(|_, upload| now.saturating_duration_since(upload.at) < LIFETIME);
}

impl Files {
    fn lock(&self) -> MutexGuard<'_, HashMap<String, Upload>> {
        self.uploads.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// For the service's own looking over: another request may never come.
    pub(crate) fn sweep(&self, now: Instant) {
        forget_left(&mut self.lock(), now);
    }

    fn room(&self, bytes: usize) -> Result<Room, ApiError> {
        let busy = || ApiError::new(ErrorCode::Busy, "too many files are being added at once");
        let bytes = u32::try_from(bytes).map_err(|_| busy())?;
        Ok(Room {
            _file: Arc::clone(&self.files)
                .try_acquire_owned()
                .map_err(|_| busy())?,
            _bytes: Arc::clone(&self.bytes)
                .try_acquire_many_owned(bytes)
                .map_err(|_| busy())?,
        })
    }

    fn start(&self, name: &str, size: usize) -> Result<WholeFile, ApiError> {
        let room = self.room(size)?;
        Ok(WholeFile {
            id: uuid::Uuid::new_v4().simple().to_string(),
            name: safe_name(name),
            content: Vec::with_capacity(size),
            room,
        })
    }

    /// A whole file, or one part of it. A refused part leaves its upload as it was.
    pub(crate) fn add(&self, request: &AddChatFile) -> Result<Added, ApiError> {
        if request.data.len() > base64_len(MAX_CHAT_FILE_BYTES) {
            return Err(too_large());
        }
        let data = STANDARD
            .decode(&request.data)
            .map_err(|_| ApiError::invalid_request("the data is not base64"))?;
        let now = Instant::now();
        let mut uploads = self.lock();
        forget_left(&mut uploads, now);
        let Some(total) = request.total else {
            if request.upload.is_some() || request.offset.is_some() {
                return Err(wrong_part("a part needs the file's total"));
            }
            if data.len() > MAX_CHAT_FILE_BYTES {
                return Err(too_large());
            }
            let mut file = self.start(&request.name, data.len())?;
            file.content.extend_from_slice(&data);
            return Ok(Added::Whole(file));
        };
        let total = total as usize;
        if total > MAX_CHAT_FILE_BYTES {
            return Err(too_large());
        }
        let mut upload = match &request.upload {
            None => {
                check_part(0, request.offset, data.len(), total)?;
                Upload {
                    instance: request.instance,
                    total,
                    file: self.start(&request.name, total)?,
                    at: now,
                }
            }
            Some(id) => {
                let held = uploads
                    .get(id)
                    .filter(|held| held.instance == request.instance && held.total == total)
                    .ok_or_else(|| ApiError::not_found("file upload", "?"))?;
                check_part(held.file.content.len(), request.offset, data.len(), total)?;
                uploads
                    .remove(id)
                    .ok_or_else(|| ApiError::not_found("file upload", "?"))?
            }
        };
        upload.file.content.extend_from_slice(&data);
        let received = upload.file.content.len();
        if received < total {
            upload.at = now;
            let id = upload.file.id.clone();
            let next = u32::try_from(received).map_err(|_| too_large())?;
            uploads.insert(id.clone(), upload);
            return Ok(Added::More { id, next });
        }
        Ok(Added::Whole(upload.file))
    }
}
