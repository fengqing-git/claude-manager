//! Bug reports and suggestions (`docs/feedback.md`). `feedback.prepare` gathers this
//! computer's logs and crash reports, cleans them (`cm_model::redact`) and keeps the copies in
//! a draft folder under the cache; the person sees the list and picks; `feedback.submit` packs
//! only the picked copies and sends them through the account server client, as the signed-in
//! person. Drafts live in memory and their folders are removed when sent, discarded, replaced
//! or at the next start. Reports the accounts' Claude sends by itself go through `claude`.

pub(crate) mod claude;
mod collect;
mod crash;
mod deliver;
mod desktop_frames;
mod gather;
mod images;
mod known;
mod pack;
mod stage;
mod system;
mod upload;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode, FeedbackLimits};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use self::stage::Staged;
use self::upload::Remote;
use crate::daemon::Daemon;

mod flow;

pub(crate) use self::claude::ClaudeReports;
pub(crate) use self::flow::{add_image, discard, prepare, remove_image, submit};

/// The whole compressed report.
pub(crate) const MAX_BUNDLE_BYTES: u64 = 25 * 1024 * 1024;
const MAX_IMAGES: usize = 6;
/// Drafts kept at once; preparing another drops the oldest.
const MAX_DRAFTS: usize = 3;
/// A draft nobody sent or discarded is dropped after this.
const DRAFT_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);

/// The drafts of reports being written, and where their files are.
pub(crate) struct Drafts {
    root: PathBuf,
    drafts: Mutex<HashMap<String, Draft>>,
}

struct Draft {
    dir: PathBuf,
    created: Instant,
    items: Vec<Staged>,
    images: Vec<Image>,
    /// What was last packed and sent, to pick up after a failure.
    sent: Option<Sent>,
    /// A send is running.
    sending: Option<CancellationToken>,
}

#[derive(Debug, Clone)]
struct Image {
    id: String,
    path: PathBuf,
    width: u32,
    height: u32,
    size: u64,
}

/// A packed zip and how far the server has it.
#[derive(Debug, Clone)]
struct Sent {
    /// Everything about the submission the zip and the server's report were made from.
    fingerprint: String,
    packed: Option<pack::Packed>,
    remote: Option<Remote>,
}

impl Drafts {
    /// Drafts under `root`, which only they use; whatever an earlier run left there goes.
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            drafts: Mutex::default(),
        }
    }

    /// Removes the folders of drafts from earlier runs. Blocking.
    pub(crate) fn clear_leftovers(&self) {
        remove_dir(&self.root);
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Draft>> {
        self.drafts.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Adds a draft, dropping expired ones and the oldest past the limit; returns the folders
    /// to remove.
    fn insert(&self, id: String, draft: Draft) -> Vec<(PathBuf, Option<CancellationToken>)> {
        let mut drafts = self.lock();
        let mut dropped = Vec::new();
        let now = Instant::now();
        let expired: Vec<String> = drafts
            .iter()
            .filter(|(_, draft)| {
                now.duration_since(draft.created) > DRAFT_LIFETIME && draft.sending.is_none()
            })
            .map(|(id, _)| id.clone())
            .collect();
        for id in expired {
            if let Some(draft) = drafts.remove(&id) {
                dropped.push((draft.dir, None));
            }
        }
        while drafts.len() >= MAX_DRAFTS {
            let Some(oldest) = drafts
                .iter()
                .min_by_key(|(_, draft)| draft.created)
                .map(|(id, _)| id.clone())
            else {
                break;
            };
            if let Some(draft) = drafts.remove(&oldest) {
                dropped.push((draft.dir, draft.sending));
            }
        }
        drafts.insert(id, draft);
        dropped
    }
}

pub(crate) fn limits() -> FeedbackLimits {
    FeedbackLimits {
        max_bundle_bytes: MAX_BUNDLE_BYTES,
        max_images: MAX_IMAGES as u32,
        max_image_bytes: images::MAX_INPUT_BYTES,
        max_title_chars: cm_proto::MAX_FEEDBACK_TITLE as u32,
        max_description_chars: cm_proto::MAX_FEEDBACK_DESCRIPTION as u32,
    }
}

/// `feedback_too_large`, with sizes as people read them.
pub(crate) fn too_large(size: Option<u64>, limit: u64) -> ApiError {
    let mut error = ApiError::new(
        ErrorCode::FeedbackTooLarge,
        "the report is larger than the server takes",
    )
    .with_param("limit", megabytes(limit));
    error = match size {
        Some(size) => error.with_param("size", megabytes(size)),
        None => error.with_param("size", format!("> {}", megabytes(limit))),
    };
    error
}

fn megabytes(bytes: u64) -> String {
    // Lossless enough for display: report sizes stay far below 2^52.
    #[allow(clippy::cast_precision_loss)]
    let value = bytes as f64 / (1024.0 * 1024.0);
    let text = format!("{value:.1}");
    format!("{} MB", text.trim_end_matches(".0"))
}

fn unknown_draft(id: &str) -> ApiError {
    ApiError::not_found("feedback draft", id)
}

fn remove_dir(dir: &Path) {
    match std::fs::remove_dir_all(dir) {
        Ok(()) => {}
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(%error, "could not remove a report draft's files"),
    }
}

async fn remove_dir_later(dir: PathBuf) {
    let _ = tokio::task::spawn_blocking(move || remove_dir(&dir)).await;
}

/// The instance ids and slots of every account, for per-account logs.
async fn accounts(daemon: &Daemon) -> Result<Vec<cm_model::Instance>, ApiError> {
    daemon.store.call(|store| store.list_instances()).await
}

fn account_name(instances: &[cm_model::Instance], id: InstanceId) -> Option<String> {
    instances
        .iter()
        .find(|instance| instance.id == id)
        .map(|instance| instance.name.as_str().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_read_as_megabytes() {
        let error = too_large(Some(27_000_000), MAX_BUNDLE_BYTES);
        assert_eq!(error.code, ErrorCode::FeedbackTooLarge);
        assert_eq!(error.param("size"), Some("25.7 MB"));
        assert_eq!(error.param("limit"), Some("25 MB"));
    }
}
