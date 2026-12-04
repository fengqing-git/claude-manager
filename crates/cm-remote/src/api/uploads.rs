use std::collections::HashMap;
use std::fmt;
use std::time::Instant;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use cm_chat_proto::{ImageType, InstanceId};
use sha2::{Digest, Sha256};

use super::crew::{BeginCrewImage, CrewImageFor};
use super::error::{ApiError, BusyReason, Missing};
use super::limits::{
    IMAGE_PART_BYTES, MAX_CONCURRENT_UPLOADS, MAX_IMAGE_BYTES, MAX_IMAGE_PARTS, UPLOAD_IDLE,
};
use super::upload::{
    BeginImage, FinishImage, ImagePart, ImageUpload, PartReceived, UploadedCrewImage,
    UploadedImage, has_signature, hex,
};
use crate::redact::Length;

/// The computer's side of one session's uploads. A part is taken only where the upload stands
/// and only when its running hash matches, so a part that failed can be sent again; an upload
/// that the session drops, or that waits [`UPLOAD_IDLE`] for a part, is abandoned.
#[derive(Debug, Default)]
pub struct Uploads {
    next_id: u64,
    active: HashMap<String, Upload>,
}

/// Whose an upload is: one finishes only as what it was begun for.
#[derive(Debug, Clone)]
enum Owner {
    Account(InstanceId),
    Crew(CrewImageFor),
}

struct Upload {
    owner: Owner,
    media_type: ImageType,
    total: usize,
    data: Vec<u8>,
    hasher: Sha256,
    parts: usize,
    touched: Instant,
}

impl fmt::Debug for Upload {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Upload")
            .field("media_type", &self.media_type)
            .field("total", &self.total)
            .field("received", &Length(self.data.len()))
            .field("parts", &self.parts)
            .finish_non_exhaustive()
    }
}

impl Uploads {
    pub fn new() -> Self {
        Self::default()
    }

    /// Takes a request strict reading has already checked.
    pub fn begin(&mut self, request: &BeginImage, now: Instant) -> Result<ImageUpload, ApiError> {
        let owner = Owner::Account(request.account);
        self.start(owner, request.media_type, request.bytes, now)
    }

    /// [`Uploads::begin`] for 協作.
    pub fn begin_crew(
        &mut self,
        request: &BeginCrewImage,
        now: Instant,
    ) -> Result<ImageUpload, ApiError> {
        let owner = Owner::Crew(request.owner.clone());
        self.start(owner, request.media_type, request.bytes, now)
    }

    fn start(
        &mut self,
        owner: Owner,
        media_type: ImageType,
        bytes: u32,
        now: Instant,
    ) -> Result<ImageUpload, ApiError> {
        let total = usize::try_from(bytes).unwrap_or(usize::MAX);
        if total > MAX_IMAGE_BYTES {
            return Err(ApiError::too_large("bytes", MAX_IMAGE_BYTES));
        }
        if total == 0 {
            return Err(ApiError::invalid("bytes"));
        }
        if media_type == ImageType::Unknown {
            return Err(ApiError::unsupported("mediaType"));
        }
        if self.active.len() >= MAX_CONCURRENT_UPLOADS {
            return Err(ApiError::Busy {
                reason: BusyReason::Uploads,
            });
        }
        self.next_id += 1;
        let id = format!("u{}", self.next_id);
        let upload = Upload {
            owner,
            media_type,
            total,
            data: Vec::new(),
            hasher: Sha256::new(),
            parts: 0,
            touched: now,
        };
        self.active.insert(id.clone(), upload);
        Ok(ImageUpload {
            upload: id,
            part_bytes: u32::try_from(IMAGE_PART_BYTES).unwrap_or(u32::MAX),
        })
    }

    pub fn part(&mut self, request: &ImagePart, now: Instant) -> Result<PartReceived, ApiError> {
        let upload = self.find(&request.upload)?;
        let received = upload.data.len();
        if usize::try_from(request.offset).ok() != Some(received) {
            return Err(ApiError::UploadOffset {
                expected: u32::try_from(received).unwrap_or(u32::MAX),
            });
        }
        if upload.parts >= MAX_IMAGE_PARTS {
            return Err(ApiError::too_large("parts", MAX_IMAGE_PARTS));
        }
        let piece = STANDARD
            .decode(&request.data)
            .ok()
            .filter(|piece| !piece.is_empty())
            .ok_or_else(|| ApiError::invalid("data"))?;
        if piece.len() > IMAGE_PART_BYTES {
            return Err(ApiError::too_large("data", IMAGE_PART_BYTES));
        }
        if received + piece.len() > upload.total {
            return Err(ApiError::too_large("bytes", upload.total));
        }
        let mut hasher = upload.hasher.clone();
        hasher.update(&piece);
        if hex(&hasher.clone().finalize()) != request.sha256 {
            return Err(ApiError::UploadHash);
        }
        upload.hasher = hasher;
        upload.data.extend_from_slice(&piece);
        upload.parts += 1;
        upload.touched = now;
        Ok(PartReceived {
            received: u32::try_from(upload.data.len()).unwrap_or(u32::MAX),
        })
    }

    /// The whole image. An upload still missing bytes stays, so that its parts can follow; one
    /// whose bytes are not of its type is dropped.
    pub fn finish(&mut self, request: &FinishImage) -> Result<UploadedImage, ApiError> {
        let Owner::Account(account) = self.find(&request.upload)?.owner else {
            return Err(missing());
        };
        let upload = self.whole(&request.upload)?;
        Ok(UploadedImage {
            account,
            media_type: upload.media_type,
            bytes: upload.data,
        })
    }

    /// [`Uploads::finish`] for 協作; a `wanted` owner's only.
    pub fn finish_crew(
        &mut self,
        id: &str,
        wanted: impl FnOnce(&CrewImageFor) -> bool,
    ) -> Result<UploadedCrewImage, ApiError> {
        let Owner::Crew(owner) = self.find(id)?.owner.clone() else {
            return Err(missing());
        };
        if !wanted(&owner) {
            return Err(missing());
        }
        let upload = self.whole(id)?;
        Ok(UploadedCrewImage {
            owner,
            media_type: upload.media_type,
            bytes: upload.data,
        })
    }

    fn whole(&mut self, id: &str) -> Result<Upload, ApiError> {
        let upload = self.find(id)?;
        if upload.data.len() < upload.total {
            return Err(ApiError::UploadOffset {
                expected: u32::try_from(upload.data.len()).unwrap_or(u32::MAX),
            });
        }
        let Some(upload) = self.active.remove(id) else {
            return Err(missing());
        };
        if !has_signature(upload.media_type, &upload.data) {
            return Err(ApiError::invalid("data"));
        }
        Ok(upload)
    }

    pub fn cancel(&mut self, upload: &str) -> bool {
        self.active.remove(upload).is_some()
    }

    /// Drops the uploads that waited [`UPLOAD_IDLE`] for a part; returns their ids.
    pub fn expire(&mut self, now: Instant) -> Vec<String> {
        let mut idle: Vec<String> = self
            .active
            .iter()
            .filter(|(_, upload)| is_idle(upload, now))
            .map(|(id, _)| id.clone())
            .collect();
        idle.sort();
        for id in &idle {
            self.active.remove(id);
        }
        idle
    }

    /// When [`Uploads::expire`] next has something to do.
    pub fn next_deadline(&self) -> Option<Instant> {
        self.active
            .values()
            .filter_map(|upload| upload.touched.checked_add(UPLOAD_IDLE))
            .min()
    }

    pub fn abandon_all(&mut self) -> usize {
        let count = self.active.len();
        self.active.clear();
        count
    }

    pub fn len(&self) -> usize {
        self.active.len()
    }

    pub fn is_empty(&self) -> bool {
        self.active.is_empty()
    }

    fn find(&mut self, id: &str) -> Result<&mut Upload, ApiError> {
        self.active.get_mut(id).ok_or_else(missing)
    }
}

fn missing() -> ApiError {
    ApiError::NotFound {
        what: Missing::Upload,
    }
}

fn is_idle(upload: &Upload, now: Instant) -> bool {
    upload
        .touched
        .checked_add(UPLOAD_IDLE)
        .is_some_and(|due| due <= now)
}

#[cfg(test)]
#[path = "uploads_tests.rs"]
mod tests;
