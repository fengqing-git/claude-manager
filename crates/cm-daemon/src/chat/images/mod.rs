//! `chat.addImage`: images for a later `send` or `chat.start`, held in memory for ten minutes
//! and one message, whole or (`imageParts`) part by part; checked to be PNG, JPEG, GIF or WebP
//! by their first bytes once whole. Images a message took are kept a while after, so that a
//! message taken back out of the queue gives its images back, and `chat.image` finds them.
//! Nothing here is logged.

mod state;
#[cfg(test)]
mod tests;

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_proto::ApiError;
use cm_proto::chat::limits::MAX_IMAGE_BYTES;
use cm_proto::chat::{ChatImage, ChatImageAdded, ImageType, InstanceId};
use tokio::time::Instant;

use state::{Held, MAX_DELIVERED_BYTES, State, Upload};

use super::runners::DeliveredImage;

#[derive(Default)]
pub(crate) struct Images {
    state: Mutex<State>,
}

pub(crate) fn sniff(bytes: &[u8]) -> Option<ImageType> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageType::Png)
    } else if bytes.starts_with(b"\xff\xd8\xff") {
        Some(ImageType::Jpeg)
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(ImageType::Gif)
    } else if bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP" {
        Some(ImageType::Webp)
    } else {
        None
    }
}

fn not_an_image() -> ApiError {
    ApiError::invalid_request("not a PNG, JPEG, GIF or WebP image within 8 MiB")
}

fn new_id() -> String {
    format!("img-{}", uuid::Uuid::new_v4().simple())
}

fn view(id: &str, held: &Held) -> ChatImage {
    ChatImage {
        id: id.to_owned(),
        media_type: held.media_type,
        bytes: u32::try_from(held.bytes.len()).unwrap_or(u32::MAX),
        thumbnail: None,
    }
}

impl Images {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A whole image of the daemon's own; its id.
    pub(crate) fn hold(&self, instance: InstanceId, bytes: Vec<u8>) -> Result<String, ApiError> {
        let now = Instant::now();
        let mut state = self.lock();
        state.forget_old(now);
        let added = Self::keep(&mut state, instance, bytes, now)?;
        Ok(added.id)
    }

    /// A whole image, or one part of it.
    pub(crate) fn add(
        &self,
        instance: InstanceId,
        data: &str,
        upload: Option<&str>,
        offset: Option<u32>,
        total: Option<u32>,
    ) -> Result<ChatImageAdded, ApiError> {
        let bytes = STANDARD.decode(data).map_err(|_| not_an_image())?;
        let now = Instant::now();
        let mut state = self.lock();
        state.forget_old(now);
        let Some(total) = total else {
            return Self::keep(&mut state, instance, bytes, now);
        };
        let total = total as usize;
        let offset = offset.unwrap_or(0) as usize;
        let id = match upload {
            None => {
                state.room(instance, total)?;
                let id = new_id();
                state.uploads.insert(
                    id.clone(),
                    Upload {
                        instance,
                        total,
                        bytes: Vec::with_capacity(total.min(MAX_IMAGE_BYTES)),
                        at: now,
                    },
                );
                id
            }
            Some(upload) => upload.to_owned(),
        };
        let part = state
            .uploads
            .get_mut(&id)
            .filter(|part| part.instance == instance && part.total == total)
            .ok_or_else(|| ApiError::not_found("image upload", "?"))?;
        if part.bytes.len() != offset || offset + bytes.len() > total {
            return Err(ApiError::invalid_request("the part is not the next one"));
        }
        part.bytes.extend_from_slice(&bytes);
        part.at = now;
        let received = part.bytes.len();
        if received < total {
            return Ok(ChatImageAdded {
                id: id.clone(),
                image: ChatImage {
                    id,
                    media_type: ImageType::Unknown,
                    bytes: u32::try_from(total).unwrap_or(u32::MAX),
                    thumbnail: None,
                },
                next: Some(u32::try_from(received).unwrap_or(u32::MAX)),
            });
        }
        let Some(whole) = state.uploads.remove(&id) else {
            return Err(ApiError::not_found("image upload", "?"));
        };
        let media_type = sniff(&whole.bytes).ok_or_else(not_an_image)?;
        let held = Held {
            instance,
            media_type,
            bytes: Arc::new(whole.bytes),
            at: now,
        };
        let image = view(&id, &held);
        state.waiting.insert(id.clone(), held);
        Ok(ChatImageAdded {
            id,
            image,
            next: None,
        })
    }

    fn keep(
        state: &mut State,
        instance: InstanceId,
        bytes: Vec<u8>,
        now: Instant,
    ) -> Result<ChatImageAdded, ApiError> {
        if bytes.len() > MAX_IMAGE_BYTES {
            return Err(not_an_image());
        }
        let media_type = sniff(&bytes).ok_or_else(not_an_image)?;
        state.room(instance, bytes.len())?;
        let id = new_id();
        let held = Held {
            instance,
            media_type,
            bytes: Arc::new(bytes),
            at: now,
        };
        let image = view(&id, &held);
        state.waiting.insert(id.clone(), held);
        Ok(ChatImageAdded {
            id,
            image,
            next: None,
        })
    }

    /// The images a message names, in order, taken out: all of them or none.
    pub(crate) fn take(
        &self,
        instance: InstanceId,
        ids: &[String],
    ) -> Result<Vec<DeliveredImage>, ApiError> {
        let mut state = self.lock();
        state.forget_old(Instant::now());
        for (index, id) in ids.iter().enumerate() {
            let is_there = state
                .waiting
                .get(id)
                .is_some_and(|held| held.instance == instance);
            if !is_there || ids[..index].contains(id) {
                return Err(ApiError::invalid_request(
                    "an image is no longer there; attach it again",
                )
                .with_param("field", "images"));
            }
        }
        let mut taken = Vec::new();
        for id in ids {
            if let Some(held) = state.waiting.remove(id) {
                taken.push(DeliveredImage {
                    image: view(id, &held),
                    bytes: held.bytes.as_ref().clone(),
                });
                Self::delivered(&mut state, id, held);
            }
        }
        Ok(taken)
    }

    fn delivered(state: &mut State, id: &str, held: Held) {
        state.delivered.retain(|(kept, _)| kept != id);
        state.delivered.push((id.to_owned(), held));
        while state
            .delivered
            .iter()
            .map(|(_, held)| held.bytes.len())
            .sum::<usize>()
            > MAX_DELIVERED_BYTES
        {
            state.delivered.remove(0);
        }
    }

    /// Images a message did not take after all, or took back: good again, under the same ids,
    /// for as long as a new one; those whose bytes are gone are left out.
    pub(crate) fn put_back(&self, instance: InstanceId, ids: &[String]) -> Vec<ChatImage> {
        let now = Instant::now();
        let mut state = self.lock();
        let mut back = Vec::new();
        for id in ids {
            let Some(at) = state
                .delivered
                .iter()
                .position(|(kept, held)| kept == id && held.instance == instance)
            else {
                continue;
            };
            let (_, held) = state.delivered.remove(at);
            let held = Held { at: now, ..held };
            back.push(view(id, &held));
            state.waiting.insert(id.clone(), held);
        }
        back
    }

    /// The bytes of an image a message took, for `chat.image`: those of one it gave back too,
    /// for the box that message went back to.
    pub(crate) fn delivered_bytes(
        &self,
        instance: InstanceId,
        id: &str,
    ) -> Option<(ImageType, Arc<Vec<u8>>)> {
        let state = self.lock();
        let delivered = state.delivered.iter().find(|(kept, _)| kept == id);
        delivered
            .map(|(_, held)| held)
            .or_else(|| state.waiting.get(id))
            .filter(|held| held.instance == instance)
            .map(|held| (held.media_type, Arc::clone(&held.bytes)))
    }
}
