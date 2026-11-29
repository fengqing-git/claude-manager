//! Remembers a verified bundle for a short while, as long as nothing it was verified from has
//! changed: every file and folder in the watched trees keeps its identity, size and both
//! modification and change times (the change time cannot be set back by a user). Any
//! difference, or [`VALID_FOR`] passing, makes the caller verify everything again.

use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

const VALID_FOR: Duration = Duration::from_secs(300);
const MAX_ENTRIES: usize = 16_384;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Stamp {
    device: u64,
    inode: u64,
    mode: u32,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl From<&fs::Metadata> for Stamp {
    fn from(metadata: &fs::Metadata) -> Self {
        Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            mode: metadata.mode(),
            size: metadata.size(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

pub(super) type Stamps = Vec<(PathBuf, Stamp)>;

/// Every entry of each tree in `trees` (links are not followed), then each path in `single`.
pub(super) fn stamps(trees: &[PathBuf], single: &[PathBuf]) -> io::Result<Stamps> {
    let mut found = Vec::new();
    let mut pending: Vec<PathBuf> = trees.to_vec();
    while let Some(path) = pending.pop() {
        let metadata = fs::symlink_metadata(&path)?;
        if metadata.is_dir() {
            for entry in fs::read_dir(&path)? {
                pending.push(entry?.path());
            }
        }
        found.push((path, Stamp::from(&metadata)));
        if found.len() > MAX_ENTRIES {
            return Err(io::Error::other("too many files to watch"));
        }
    }
    for path in single {
        found.push((path.clone(), Stamp::from(&fs::symlink_metadata(path)?)));
    }
    found.sort_by(|first, second| first.0.cmp(&second.0));
    Ok(found)
}

pub(super) struct Cache<T> {
    entry: Mutex<Option<(Stamps, Instant, T)>>,
}

impl<T: Clone> Cache<T> {
    pub(super) const fn new() -> Self {
        Self {
            entry: Mutex::new(None),
        }
    }

    pub(super) fn get(&self, current: &Stamps, now: Instant) -> Option<T> {
        let entry = self.entry.lock().unwrap_or_else(PoisonError::into_inner);
        let (stamps, verified_at, value) = entry.as_ref()?;
        (stamps == current && now.saturating_duration_since(*verified_at) < VALID_FOR)
            .then(|| value.clone())
    }

    /// Keeps `value` when the stamps taken before verifying still hold after it.
    pub(super) fn put(&self, before: Stamps, after: &Stamps, verified_at: Instant, value: T) {
        let mut entry = self.entry.lock().unwrap_or_else(PoisonError::into_inner);
        *entry = (before == *after).then_some((before, verified_at, value));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_change_or_time_passing_requires_verifying_again() {
        let dir = tempfile::tempdir().unwrap();
        let tree = dir.path().join("bundle");
        fs::create_dir_all(tree.join("lib")).unwrap();
        fs::write(tree.join("node"), b"program").unwrap();
        fs::write(tree.join("lib/entry.mjs"), b"entry").unwrap();
        let plist = dir.path().join("Info.plist");
        fs::write(&plist, b"plist").unwrap();
        let watched = || stamps(std::slice::from_ref(&tree), std::slice::from_ref(&plist)).unwrap();

        let cache = Cache::new();
        let start = Instant::now();
        let before = watched();
        assert_eq!(before.len(), 5);
        cache.put(before.clone(), &watched(), start, 7);
        assert_eq!(cache.get(&watched(), start), Some(7));
        assert_eq!(cache.get(&watched(), start + VALID_FOR), None);

        // The same size and modification time still counts as a change.
        let entry = tree.join("lib/entry.mjs");
        let modified = fs::metadata(&entry).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        fs::write(&entry, b"ENTRY").unwrap();
        fs::File::options()
            .write(true)
            .open(&entry)
            .unwrap()
            .set_modified(modified)
            .unwrap();
        assert_eq!(cache.get(&watched(), start), None);

        cache.put(watched(), &watched(), start, 8);
        assert_eq!(cache.get(&watched(), start), Some(8));
        fs::write(tree.join("lib/extra.mjs"), b"extra").unwrap();
        assert_eq!(cache.get(&watched(), start), None);

        cache.put(watched(), &watched(), start, 9);
        fs::write(&plist, b"other").unwrap();
        assert_eq!(cache.get(&watched(), start), None);

        // A change while verifying is never remembered.
        let before = watched();
        fs::write(tree.join("node"), b"replaced").unwrap();
        cache.put(before, &watched(), start, 10);
        assert_eq!(cache.get(&watched(), start), None);
    }
}
