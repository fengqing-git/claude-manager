//! Copies of the user's own small files (configuration, hooks), kept by content hash so a
//! changed file can be put back. Bounded in total size; past the bound, files simply have
//! no copy.

use std::collections::BTreeSet;
use std::io;
use std::path::PathBuf;

use crate::bytes::sha256;
use crate::store::write_private;

/// Largest single file kept.
pub(crate) const MAX_COPY: u64 = 1024 * 1024;
/// All copies together.
const MAX_TOTAL: u64 = 64 * 1024 * 1024;

pub(crate) struct Blobs {
    dir: PathBuf,
    total: u64,
}

impl Blobs {
    pub(crate) fn open(dir: PathBuf) -> io::Result<Self> {
        crate::store::create_private_dir(&dir)?;
        let mut total = 0;
        for entry in std::fs::read_dir(&dir)? {
            total += entry?.metadata()?.len();
        }
        Ok(Self { dir, total })
    }

    /// Keeps a copy and returns its id, or `None` when it is too large to keep.
    pub(crate) fn put(&mut self, bytes: &[u8]) -> Option<String> {
        let size = u64::try_from(bytes.len()).ok()?;
        if size > MAX_COPY {
            return None;
        }
        let id = sha256(bytes);
        let path = self.dir.join(&id);
        if path.exists() {
            return Some(id);
        }
        if self.total + size > MAX_TOTAL {
            tracing::warn!("no room left for copies of guarded files");
            return None;
        }
        match write_private(&path, bytes) {
            Ok(()) => {
                self.total += size;
                Some(id)
            }
            Err(error) => {
                tracing::warn!(%error, "could not keep a copy of a guarded file");
                None
            }
        }
    }

    pub(crate) fn get(&self, id: &str) -> Option<Vec<u8>> {
        if !is_id(id) {
            return None;
        }
        let bytes = std::fs::read(self.dir.join(id)).ok()?;
        (sha256(&bytes) == id).then_some(bytes)
    }

    /// Removes copies nothing refers to any more.
    pub(crate) fn retain(&mut self, keep: &BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return;
        };
        for entry in entries.filter_map(Result::ok) {
            let name = entry.file_name();
            let is_kept = name.to_str().is_some_and(|name| keep.contains(name));
            if !is_kept {
                let size = entry.metadata().map_or(0, |meta| meta.len());
                if std::fs::remove_file(entry.path()).is_ok() {
                    self.total = self.total.saturating_sub(size);
                }
            }
        }
    }
}

fn is_id(id: &str) -> bool {
    id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit())
}
