//! What the image store holds: images waiting for their message, uploads coming in parts, and
//! images a message took, with how long each is kept and how much may wait.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use cm_proto::chat::limits::IMAGE_ID_LIFETIME_SECONDS;
use cm_proto::chat::{ImageType, InstanceId};
use cm_proto::{ApiError, ErrorCode};
use tokio::time::Instant;

const LIFETIME: Duration = Duration::from_secs(IMAGE_ID_LIFETIME_SECONDS);
/// What a message's images stay findable for after it took them.
const DELIVERED_LIFETIME: Duration = Duration::from_secs(60 * 60);
const MAX_WAITING_PER_ACCOUNT: usize = 32;
const MAX_WAITING_BYTES: usize = 128 * 1024 * 1024;
pub(super) const MAX_DELIVERED_BYTES: usize = 64 * 1024 * 1024;

pub(super) struct Held {
    pub(super) instance: InstanceId,
    pub(super) media_type: ImageType,
    pub(super) bytes: Arc<Vec<u8>>,
    pub(super) at: Instant,
}

pub(super) struct Upload {
    pub(super) instance: InstanceId,
    pub(super) total: usize,
    pub(super) bytes: Vec<u8>,
    pub(super) at: Instant,
}

#[derive(Default)]
pub(super) struct State {
    pub(super) waiting: HashMap<String, Held>,
    pub(super) uploads: HashMap<String, Upload>,
    /// Oldest first.
    pub(super) delivered: Vec<(String, Held)>,
}

impl State {
    pub(super) fn forget_old(&mut self, now: Instant) {
        let fresh = |at: Instant| now.saturating_duration_since(at) < LIFETIME;
        self.waiting.retain(|_, held| fresh(held.at));
        self.uploads.retain(|_, upload| fresh(upload.at));
        self.delivered
            .retain(|(_, held)| now.saturating_duration_since(held.at) < DELIVERED_LIFETIME);
    }

    pub(super) fn room(&self, instance: InstanceId, adding: usize) -> Result<(), ApiError> {
        let of_account = self
            .waiting
            .values()
            .filter(|held| held.instance == instance)
            .count()
            + self
                .uploads
                .values()
                .filter(|upload| upload.instance == instance)
                .count();
        let bytes: usize = self
            .waiting
            .values()
            .map(|held| held.bytes.len())
            .sum::<usize>()
            + self
                .uploads
                .values()
                .map(|upload| upload.total)
                .sum::<usize>();
        if of_account >= MAX_WAITING_PER_ACCOUNT || bytes + adding > MAX_WAITING_BYTES {
            return Err(ApiError::new(
                ErrorCode::Busy,
                "too many images wait for their message",
            ));
        }
        Ok(())
    }
}
