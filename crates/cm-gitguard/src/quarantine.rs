//! What the guard took out of shared repositories: one folder per item under
//! `quarantine/<id>/`, holding a manifest and the saved files. Bounded in count and size;
//! the oldest items lose their saved files first.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::bytes::Bytes;
use crate::store::{create_private_dir, write_private};

/// Items whose saved files are kept.
const MAX_KEPT: usize = 300;
/// Items listed at all.
const MAX_LISTED: usize = 1000;
/// Saved files of all items together.
const MAX_BYTES: u64 = 256 * 1024 * 1024;
/// Changes to the same path within this time join the item before them.
pub(crate) const REPEAT_WINDOW: Duration = Duration::from_secs(60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemKind {
    /// Dangerous entries taken out of a configuration file.
    Config,
    /// Files moved out of a hooks folder.
    Hook,
    /// A `.git` file, `commondir` file, or symbolic link moved away.
    Link,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ItemState {
    Quarantined,
    Restored,
    Expired,
}

/// What the guard left at a path in place of what it took.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Left {
    Nothing,
    File { sha256: String },
    Link { target: Bytes },
}

/// One thing taken out, and what is needed to put it back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Saved {
    pub(crate) path: PathBuf,
    pub(crate) is_symlink: bool,
    pub(crate) mode: u32,
    /// The saved file in the item's folder, for regular files.
    pub(crate) file: Option<String>,
    pub(crate) target: Option<Bytes>,
    pub(crate) left: Left,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Manifest {
    pub(crate) id: u64,
    pub(crate) time: Timestamp,
    pub(crate) kind: ItemKind,
    pub(crate) folder: PathBuf,
    pub(crate) repo: PathBuf,
    pub(crate) path: PathBuf,
    pub(crate) details: Vec<String>,
    pub(crate) accounts: Vec<String>,
    pub(crate) state: ItemState,
    pub(crate) saved: Vec<Saved>,
    /// Further changes joined into this item.
    #[serde(default)]
    pub(crate) repeats: u32,
}

impl Manifest {
    /// Whether every saved thing can be put back (files too large to keep cannot).
    pub(crate) fn is_restorable(&self) -> bool {
        self.state == ItemState::Quarantined
            && self
                .saved
                .iter()
                .all(|saved| saved.is_symlink || saved.file.is_some())
    }
}

pub(crate) struct Quarantine {
    dir: PathBuf,
    /// Oldest first.
    items: Vec<Manifest>,
}

impl Quarantine {
    pub(crate) fn open(dir: PathBuf) -> io::Result<Self> {
        create_private_dir(&dir)?;
        let mut items: Vec<Manifest> = std::fs::read_dir(&dir)?
            .filter_map(Result::ok)
            .filter_map(|entry| std::fs::read(entry.path().join("manifest.json")).ok())
            .filter_map(|bytes| serde_json::from_slice(&bytes).ok())
            .collect();
        items.sort_by_key(|item| item.id);
        Ok(Self { dir, items })
    }

    pub(crate) fn item_dir(&self, id: u64) -> PathBuf {
        self.dir.join(id.to_string())
    }

    pub(crate) fn items(&self) -> &[Manifest] {
        &self.items
    }

    pub(crate) fn get(&self, id: u64) -> Option<&Manifest> {
        self.items.iter().find(|item| item.id == id)
    }

    /// The latest item for `path`, if it is recent and still quarantined, for joining.
    pub(crate) fn recent(&self, path: &Path, kind: ItemKind, now: Timestamp) -> Option<u64> {
        let item = self
            .items
            .iter()
            .rev()
            .find(|item| item.path == path && item.kind == kind)?;
        let age = now.duration_since(item.time);
        let window = jiff::SignedDuration::try_from(REPEAT_WINDOW).ok()?;
        (item.state == ItemState::Quarantined && age < window).then_some(item.id)
    }

    pub(crate) fn read_saved(&self, id: u64, file: &str) -> io::Result<Vec<u8>> {
        std::fs::read(self.item_dir(id).join(file))
    }

    /// Records a new item with its saved files (`name`, bytes).
    pub(crate) fn add(
        &mut self,
        manifest: Manifest,
        files: &[(String, Vec<u8>)],
    ) -> io::Result<()> {
        let dir = self.item_dir(manifest.id);
        create_private_dir(&dir)?;
        for (name, bytes) in files {
            write_private(&dir.join(name), bytes)?;
        }
        write_manifest(&dir, &manifest)?;
        self.items.push(manifest);
        self.enforce_limits();
        Ok(())
    }

    /// Saves more files into an existing item and rewrites its manifest.
    pub(crate) fn update(
        &mut self,
        manifest: Manifest,
        files: &[(String, Vec<u8>)],
    ) -> io::Result<()> {
        let dir = self.item_dir(manifest.id);
        for (name, bytes) in files {
            write_private(&dir.join(name), bytes)?;
        }
        write_manifest(&dir, &manifest)?;
        if let Some(item) = self.items.iter_mut().find(|item| item.id == manifest.id) {
            *item = manifest;
        }
        Ok(())
    }

    fn enforce_limits(&mut self) {
        let mut kept: Vec<usize> = (0..self.items.len())
            .filter(|&index| self.items[index].state == ItemState::Quarantined)
            .collect();
        let mut bytes: u64 = kept.iter().map(|&index| self.size_of(index)).sum();
        while !kept.is_empty() && (kept.len() > MAX_KEPT || bytes > MAX_BYTES) {
            let index = kept.remove(0);
            bytes = bytes.saturating_sub(self.size_of(index));
            self.expire(index);
        }
        while self.items.len() > MAX_LISTED {
            let item = self.items.remove(0);
            let _ = std::fs::remove_dir_all(self.item_dir(item.id));
        }
    }

    fn size_of(&self, index: usize) -> u64 {
        let dir = self.item_dir(self.items[index].id);
        std::fs::read_dir(dir).map_or(0, |entries| {
            entries
                .filter_map(Result::ok)
                .filter_map(|entry| entry.metadata().ok())
                .map(|meta| meta.len())
                .sum()
        })
    }

    fn expire(&mut self, index: usize) {
        let dir = self.item_dir(self.items[index].id);
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.filter_map(Result::ok) {
                if entry.file_name() != "manifest.json" {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        let item = &mut self.items[index];
        item.state = ItemState::Expired;
        if let Err(error) = write_manifest(&dir, item) {
            tracing::warn!(%error, "could not record an expired item");
        }
    }
}

fn write_manifest(dir: &Path, manifest: &Manifest) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(manifest).map_err(io::Error::other)?;
    write_private(&dir.join("manifest.json"), &bytes)
}
