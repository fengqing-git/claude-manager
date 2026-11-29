//! What Claude sent, kept on this computer so the person can see exactly that: the text, the
//! list of attached files and the screenshots (the PNG sent and a preview), one folder per
//! report in the app's data folder, which Linux never sees. The newest 50 are kept, for 90 days
//! at most. All blocking.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_model::InstanceId;
use cm_proto::{
    ClaudeFeedback, ClaudeFeedbackImage, ClaudeFeedbackSummary, FeedbackItem, FeedbackKind,
};
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::screenshots::Picture;

const RECORD: &str = "report.json";
const MAX_RECORD_BYTES: u64 = 1024 * 1024;
const MAX_PREVIEW_BYTES: u64 = 8 * 1024 * 1024;
const MAX_KEPT: usize = 50;
const KEPT_FOR: SignedDuration = SignedDuration::from_hours(90 * 24);
const FORMAT: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Record {
    pub(super) format: u32,
    pub(super) id: String,
    pub(super) reference: String,
    pub(super) kind: FeedbackKind,
    pub(super) title: String,
    pub(super) description: String,
    pub(super) instance: InstanceId,
    pub(super) account: String,
    pub(super) sent_at: Timestamp,
    /// The hash of the summary as Claude wrote it, for the once-a-day rule.
    pub(super) summary_key: String,
    pub(super) items: Vec<FeedbackItem>,
    pub(super) images: Vec<ImageRecord>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ImageRecord {
    pub(super) width: u32,
    pub(super) height: u32,
    pub(super) size: u64,
}

impl Record {
    pub(super) fn summary(&self) -> ClaudeFeedbackSummary {
        ClaudeFeedbackSummary {
            id: self.id.clone(),
            reference: self.reference.clone(),
            kind: self.kind,
            title: self.title.clone(),
            instance: self.instance,
            account: self.account.clone(),
            sent_at: self.sent_at,
            items: u32::try_from(self.items.len()).unwrap_or(u32::MAX),
            images: u32::try_from(self.images.len()).unwrap_or(u32::MAX),
        }
    }
}

pub(super) struct Ledger {
    root: PathBuf,
}

impl Ledger {
    pub(super) fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Keeps `record` with its pictures, whole or not at all, and drops the oldest past the
    /// limits.
    pub(super) fn save(&self, record: &Record, pictures: &[Picture]) -> io::Result<()> {
        if let Some(parent) = self.root.parent() {
            cm_platform::create_private_dir(parent).map_err(io::Error::other)?;
        }
        cm_platform::create_private_dir(&self.root).map_err(io::Error::other)?;
        let staging = self.root.join(format!(".{}.tmp", record.id));
        remove(&staging);
        cm_platform::create_private_dir(&staging).map_err(io::Error::other)?;
        let written = (|| {
            for (index, picture) in pictures.iter().enumerate() {
                fs::write(staging.join(png_name(index)), &picture.png)?;
                fs::write(staging.join(preview_name(index)), &picture.preview)?;
            }
            let text = serde_json::to_vec_pretty(record).map_err(io::Error::other)?;
            fs::write(staging.join(RECORD), text)?;
            fs::rename(&staging, self.root.join(&record.id))
        })();
        if written.is_err() {
            remove(&staging);
        }
        written?;
        self.prune(record.sent_at);
        Ok(())
    }

    /// Every record kept, newest first; unreadable ones are left out.
    pub(super) fn list(&self) -> Vec<Record> {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut records: Vec<Record> = entries
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name().into_string().ok()?;
                if name.starts_with('.') && name.ends_with(".tmp") {
                    remove(&entry.path());
                    return None;
                }
                is_id(&name).then_some(())?;
                read_record(&entry.path()).filter(|record| record.id == name)
            })
            .collect();
        records.sort_by_key(|record| std::cmp::Reverse(record.sent_at));
        records
    }

    /// Exactly what was sent, with previews of the screenshots.
    pub(super) fn get(&self, id: &str) -> Option<ClaudeFeedback> {
        if !is_id(id) {
            return None;
        }
        let dir = self.root.join(id);
        let record = read_record(&dir).filter(|record| record.id == id)?;
        let images = record
            .images
            .iter()
            .enumerate()
            .map(|(index, image)| {
                let preview = read_bounded(&dir.join(preview_name(index)), MAX_PREVIEW_BYTES)
                    .map(|bytes| format!("data:image/jpeg;base64,{}", STANDARD.encode(bytes)))
                    .unwrap_or_default();
                ClaudeFeedbackImage {
                    width: image.width,
                    height: image.height,
                    size: image.size,
                    preview,
                    path: dir.join(png_name(index)).display().to_string(),
                }
            })
            .collect();
        Some(ClaudeFeedback {
            summary: record.summary(),
            description: record.description,
            items: record.items,
            images,
        })
    }

    /// Removes every record, as removing all data does.
    pub(super) fn clear(&self) {
        remove(&self.root);
    }

    fn prune(&self, now: Timestamp) {
        for (index, record) in self.list().into_iter().enumerate() {
            if index >= MAX_KEPT || now.duration_since(record.sent_at) > KEPT_FOR {
                remove(&self.root.join(&record.id));
            }
        }
    }
}

fn png_name(index: usize) -> String {
    format!("{:02}.png", index + 1)
}

fn preview_name(index: usize) -> String {
    format!("{:02}.jpg", index + 1)
}

fn is_id(name: &str) -> bool {
    uuid::Uuid::parse_str(name).is_ok_and(|id| id.hyphenated().to_string() == name)
}

fn read_record(dir: &Path) -> Option<Record> {
    let bytes = read_bounded(&dir.join(RECORD), MAX_RECORD_BYTES)?;
    let record: Record = serde_json::from_slice(&bytes).ok()?;
    (record.format == FORMAT).then_some(record)
}

/// A regular file of at most `limit` bytes, not through a link.
fn read_bounded(path: &Path, limit: u64) -> Option<Vec<u8>> {
    let metadata = fs::symlink_metadata(path).ok()?;
    if !metadata.is_file() || metadata.len() > limit {
        return None;
    }
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(limit + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= limit).then_some(bytes)
}

fn remove(path: &Path) {
    match fs::remove_dir_all(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::warn!(%error, "could not remove a kept report of Claude's"),
    }
}

#[cfg(test)]
mod tests {
    use cm_proto::FeedbackItemKind;

    use super::*;

    fn record(id: &str, sent_at: Timestamp) -> Record {
        Record {
            format: FORMAT,
            id: id.to_owned(),
            reference: "K7M2Q9XD".into(),
            kind: FeedbackKind::Bug,
            title: "Browser MCP fails".into(),
            description: "It says ECONNRESET.".into(),
            instance: InstanceId::generate(),
            account: "Work".into(),
            sent_at,
            summary_key: "ab".repeat(32),
            items: vec![FeedbackItem {
                name: "system.json".into(),
                kind: FeedbackItemKind::System,
                size: 12,
                instance: None,
                date: None,
                process: None,
                truncated: false,
                redactions: 1,
            }],
            images: vec![ImageRecord {
                width: 4,
                height: 2,
                size: 3,
            }],
        }
    }

    fn picture() -> Picture {
        Picture {
            png: b"png".to_vec(),
            preview: b"jpeg".to_vec(),
            width: 4,
            height: 2,
        }
    }

    fn id() -> String {
        uuid::Uuid::new_v4().to_string()
    }

    #[test]
    fn keeps_what_was_sent_and_shows_it_back() {
        let dir = tempfile::tempdir().unwrap();
        let ledger = Ledger::new(dir.path().join("feedback").join("claude"));
        let first = record(&id(), Timestamp::now() - SignedDuration::from_mins(5));
        let second = record(&id(), Timestamp::now());
        ledger.save(&first, &[picture()]).unwrap();
        ledger.save(&second, &[picture()]).unwrap();
        let listed = ledger.list();
        assert_eq!(listed, [second.clone(), first.clone()]);
        let shown = ledger.get(&first.id).unwrap();
        assert_eq!(shown.summary.reference, "K7M2Q9XD");
        assert_eq!(shown.summary.images, 1);
        assert_eq!(shown.description, first.description);
        assert_eq!(shown.items, first.items);
        assert_eq!(
            shown.images[0].preview,
            format!("data:image/jpeg;base64,{}", STANDARD.encode(b"jpeg"))
        );
        assert_eq!(fs::read(&shown.images[0].path).unwrap(), b"png");
        assert!(ledger.get("../etc").is_none());
        assert!(ledger.get(&id()).is_none());
        ledger.clear();
        assert!(ledger.list().is_empty());
    }

    #[test]
    fn drops_the_oldest_and_whatever_is_unreadable() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("claude");
        let ledger = Ledger::new(root.clone());
        let old = record(
            &id(),
            Timestamp::now() - SignedDuration::from_hours(91 * 24),
        );
        ledger.save(&old, &[]).unwrap();
        for _ in 0..MAX_KEPT {
            ledger.save(&record(&id(), Timestamp::now()), &[]).unwrap();
        }
        let listed = ledger.list();
        assert_eq!(listed.len(), MAX_KEPT);
        assert!(!listed.iter().any(|record| record.id == old.id));
        fs::create_dir_all(root.join(id())).unwrap();
        fs::write(root.join("notes.txt"), "x").unwrap();
        fs::create_dir_all(root.join(".leftover.tmp")).unwrap();
        assert_eq!(ledger.list().len(), MAX_KEPT);
        assert!(!root.join(".leftover.tmp").exists());
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_a_link_out_of_its_folder() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("claude");
        let ledger = Ledger::new(root.clone());
        let kept = record(&id(), Timestamp::now());
        ledger.save(&kept, &[picture()]).unwrap();
        let outside = dir.path().join("secret.jpg");
        fs::write(&outside, b"secret").unwrap();
        let preview = root.join(&kept.id).join(preview_name(0));
        fs::remove_file(&preview).unwrap();
        std::os::unix::fs::symlink(&outside, &preview).unwrap();
        assert_eq!(ledger.get(&kept.id).unwrap().images[0].preview, "");
    }
}
