//! The guard's own files in the app's data folder: one record per guarded folder (its
//! baselines and whether an account could change it), and a counter for item ids.

use std::collections::BTreeMap;
#[cfg(unix)]
use std::fs::OpenOptions;
use std::io;
#[cfg(unix)]
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::baseline::Baseline;
use crate::bytes::sha256;

/// The guarded state of one shared folder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct FolderRecord {
    pub(crate) path: PathBuf,
    /// Set from when an account that can change the folder starts until the check after
    /// the last one stops. Kept on disk so a crash in between is noticed at the next start.
    pub(crate) epoch: Option<Epoch>,
    pub(crate) files: BTreeMap<PathBuf, Baseline>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Epoch {
    pub(crate) since: Timestamp,
    /// Commands of the accounts that could change the folder, such as `claude2`.
    pub(crate) accounts: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Counters {
    next_id: u64,
}

pub(crate) struct Store {
    dir: PathBuf,
}

impl Store {
    pub(crate) fn open(dir: PathBuf) -> io::Result<Self> {
        create_private_dir(&dir.join("folders"))?;
        create_private_dir(&dir.join("quarantine"))?;
        Ok(Self { dir })
    }

    fn folder_file(&self, folder: &Path) -> PathBuf {
        let key = sha256(folder.as_os_str().as_encoded_bytes());
        self.dir.join("folders").join(format!("{key}.json"))
    }

    /// Whether a record of the folder may be on disk, readable or not.
    pub(crate) fn may_have_folder(&self, folder: &Path) -> bool {
        match std::fs::symlink_metadata(self.folder_file(folder)) {
            Ok(_) => true,
            Err(error) => error.kind() != io::ErrorKind::NotFound,
        }
    }

    pub(crate) fn load_folder(&self, folder: &Path) -> Option<FolderRecord> {
        let bytes = std::fs::read(self.folder_file(folder)).ok()?;
        match serde_json::from_slice::<FolderRecord>(&bytes) {
            Ok(record) if record.path == folder => Some(record),
            Ok(_) => None,
            Err(error) => {
                tracing::warn!(%error, "could not read a guarded folder's record");
                None
            }
        }
    }

    pub(crate) fn save_folder(&self, record: &FolderRecord) -> io::Result<()> {
        let bytes = serde_json::to_vec(record).map_err(io::Error::other)?;
        write_private(&self.folder_file(&record.path), &bytes)
    }

    pub(crate) fn remove_folder(&self, folder: &Path) {
        let _ = std::fs::remove_file(self.folder_file(folder));
    }

    /// Every folder record on disk, including folders no longer guarded.
    pub(crate) fn folder_records(&self) -> Vec<FolderRecord> {
        let Ok(entries) = std::fs::read_dir(self.dir.join("folders")) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .filter_map(|entry| std::fs::read(entry.path()).ok())
            .filter_map(|bytes| serde_json::from_slice(&bytes).ok())
            .collect()
    }

    /// The next item id; ids are never reused.
    pub(crate) fn take_id(&self) -> io::Result<u64> {
        let path = self.dir.join("counters.json");
        let mut counters: Counters = std::fs::read(&path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default();
        counters.next_id = counters.next_id.max(1);
        let id = counters.next_id;
        counters.next_id += 1;
        let bytes = serde_json::to_vec(&counters).map_err(io::Error::other)?;
        write_private(&path, &bytes)?;
        Ok(id)
    }
}

#[cfg(unix)]
pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)
}

/// Writes a file readable only by the user, replacing any old one in one step.
#[cfg(unix)]
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temp)?;
    let written = file.write_all(bytes).and_then(|()| file.sync_all());
    match written.and_then(|()| std::fs::rename(&temp, path)) {
        Ok(()) => Ok(()),
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            Err(error)
        }
    }
}

#[cfg(windows)]
pub(crate) fn create_private_dir(path: &Path) -> io::Result<()> {
    cm_platform::create_private_dir(path).map_err(io::Error::other)
}

#[cfg(windows)]
pub(crate) fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    crate::fsops::replace(path, bytes, 0o600)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_a_record_again_replaces_it_without_leftovers() {
        let temp = tempfile::tempdir().expect("temp dir");
        let store = Store::open(temp.path().join("guard")).expect("store");
        let mut record = FolderRecord {
            path: temp.path().join("shared"),
            ..FolderRecord::default()
        };
        store.save_folder(&record).expect("first save");
        record.epoch = Some(Epoch {
            since: Timestamp::now(),
            accounts: vec!["claude2".to_owned()],
        });
        store
            .save_folder(&record)
            .expect("second save replaces the first");
        let loaded = store.load_folder(&record.path).expect("saved record");
        assert_eq!(loaded.epoch, record.epoch);
        assert_eq!(store.take_id().expect("first id"), 1);
        assert_eq!(store.take_id().expect("second id"), 2);
        let records = std::fs::read_dir(temp.path().join("guard/folders"))
            .expect("records")
            .count();
        assert_eq!(records, 1);
    }
}
