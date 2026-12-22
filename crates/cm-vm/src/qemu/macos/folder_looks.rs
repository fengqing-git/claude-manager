//! Looks at folders on the disk. On a network volume that went away a look may never end, so each
//! has a thread of its own and is waited for only so long.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::error::VmError;

/// How long a folder has to answer.
const LIMIT: Duration = Duration::from_secs(5);

/// Whether a path is a canonical directory. May block for as long as it likes.
type Look = Arc<dyn Fn(&Path) -> io::Result<bool> + Send + Sync>;

pub(crate) struct FolderLooks {
    look: Look,
    limit: Duration,
}

impl Default for FolderLooks {
    fn default() -> Self {
        Self {
            look: Arc::new(is_canonical_directory),
            limit: LIMIT,
        }
    }
}

impl FolderLooks {
    /// Fails unless each of `folders` is a canonical directory. All are looked at side by side,
    /// so that however many do not answer, this takes no longer than the limit.
    pub(crate) async fn check(&self, folders: Vec<PathBuf>) -> Result<(), VmError> {
        let looks: Vec<_> = folders
            .into_iter()
            .map(|folder| {
                let look = Arc::clone(&self.look);
                let path = folder.clone();
                // One that is given up on keeps its thread until the disk answers.
                let found = tokio::task::spawn_blocking(move || look(&path));
                (folder, tokio::time::timeout(self.limit, found))
            })
            .collect();
        for (folder, found) in looks {
            let is_canonical = match found.await {
                Ok(found) => found.unwrap_or_else(|broken_off| Err(broken_off.into())),
                Err(_) => Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!(
                        "{} did not answer within {:?}",
                        folder.display(),
                        self.limit
                    ),
                )),
            }
            .map_err(VmError::io("resolving a shared folder"))?;
            if !is_canonical {
                return Err(VmError::InvalidSpec(format!(
                    "shared folder {} is not a canonical directory",
                    folder.display()
                )));
            }
        }
        Ok(())
    }
}

fn is_canonical_directory(path: &Path) -> io::Result<bool> {
    let canonical = std::fs::canonicalize(path)?;
    Ok(canonical == path && canonical.is_dir())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
pub(crate) mod tests {
    use std::sync::mpsc::{self, Sender};
    use std::time::Instant;

    use parking_lot::Mutex;

    use super::*;

    /// A disk where every folder is fine, except that the silent ones do not answer while this
    /// lives. Dropping it ends those looks, which the runtime of a test waits for.
    pub(crate) struct FakeDisk {
        looked_at: Arc<Mutex<Vec<String>>>,
        _silence: Sender<()>,
    }

    impl FakeDisk {
        pub(crate) fn new(silent: &'static [&'static str], limit: Duration) -> (Self, FolderLooks) {
            let looked_at = Arc::new(Mutex::new(Vec::new()));
            let (silence, until_dropped) = mpsc::channel::<()>();
            let until_dropped = Mutex::new(until_dropped);
            let noted = Arc::clone(&looked_at);
            let looks = FolderLooks {
                look: Arc::new(move |path: &Path| {
                    noted.lock().push(path.display().to_string());
                    if silent.iter().any(|folder| Path::new(folder) == path) {
                        let _ = until_dropped.lock().recv();
                    }
                    Ok(true)
                }),
                limit,
            };
            let disk = Self {
                looked_at,
                _silence: silence,
            };
            (disk, looks)
        }

        /// The folders looked at since this was last asked, sorted.
        pub(crate) fn looked_at(&self) -> Vec<String> {
            let mut folders = std::mem::take(&mut *self.looked_at.lock());
            folders.sort();
            folders
        }
    }

    fn paths(folders: &[&str]) -> Vec<PathBuf> {
        folders.iter().map(PathBuf::from).collect()
    }

    #[tokio::test]
    async fn a_folder_that_does_not_answer_is_named_once_its_time_is_up() {
        let limit = Duration::from_millis(500);
        let (_disk, looks) = FakeDisk::new(&["/b", "/c", "/d", "/e"], limit);
        let started = Instant::now();
        let error = looks
            .check(paths(&["/a", "/b", "/c", "/d", "/e"]))
            .await
            .unwrap_err();
        assert!(started.elapsed() < limit * 4, "one limit, not their sum");
        assert!(
            matches!(&error, VmError::Io { source, .. }
                if source.kind() == io::ErrorKind::TimedOut
                    && source.to_string() == "/b did not answer within 500ms"),
            "{error:?}"
        );
    }

    #[tokio::test]
    async fn folders_are_looked_at_side_by_side() {
        let patience = Duration::from_secs(10);
        let (began, other_began) = mpsc::channel();
        let other_began = Mutex::new(other_began);
        let looks = FolderLooks {
            look: Arc::new(move |path: &Path| {
                if path == Path::new("/a") {
                    // Runs out of patience if `/b` has to wait for this answer.
                    let waited = other_began.lock().recv_timeout(patience);
                    return waited.map(|()| true).map_err(io::Error::other);
                }
                began.send(()).map(|()| true).map_err(io::Error::other)
            }),
            limit: patience * 2,
        };
        looks.check(paths(&["/a", "/b"])).await.unwrap();
    }
}
