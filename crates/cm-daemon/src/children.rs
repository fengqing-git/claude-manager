//! Records of the child processes the daemon starts, kept in `run/pids/` so the next daemon
//! can stop them if this one dies.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_platform::{ProcessIdentity, terminate};

use crate::errors::Chain;

#[derive(Debug, Clone)]
pub(crate) struct ChildRegistry {
    dir: PathBuf,
}

impl ChildRegistry {
    pub(crate) fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Remembers a child that was just started.
    pub(crate) fn record(&self, pid: u32) {
        let result = ProcessIdentity::of(pid).and_then(|identity| match identity {
            Some(identity) => {
                let json = serde_json::to_vec(&identity).map_err(io::Error::other)?;
                std::fs::write(self.record_path(pid), json)
            }
            None => Ok(()),
        });
        if let Err(error) = result {
            tracing::warn!(pid, error = %Chain(&error), "could not record a child process");
        }
    }

    pub(crate) fn forget(&self, pid: u32) {
        match std::fs::remove_file(self.record_path(pid)) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(pid, error = %Chain(&error), "could not remove a child record");
            }
        }
    }

    /// Stops every recorded process that is still the same program, then clears the records.
    /// Blocks for up to `grace` per process.
    pub(crate) fn stop_all(&self, grace: Duration) {
        for (path, identity) in self.records() {
            match terminate(&identity, grace) {
                Ok(outcome) => {
                    tracing::info!(
                        pid = identity.pid,
                        ?outcome,
                        "cleaned up a leftover process"
                    );
                }
                Err(error) => {
                    tracing::warn!(pid = identity.pid, error = %Chain(&error), "could not stop a leftover process");
                }
            }
            if let Err(error) = std::fs::remove_file(&path) {
                tracing::warn!(error = %Chain(&error), "could not remove a child record");
            }
        }
    }

    fn records(&self) -> Vec<(PathBuf, ProcessIdentity)> {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return Vec::new();
        };
        entries
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| {
                path.extension()
                    .is_some_and(|extension| extension == "json")
            })
            .filter_map(|path| read_record(&path).map(|identity| (path, identity)))
            .collect()
    }

    fn record_path(&self, pid: u32) -> PathBuf {
        self.dir.join(format!("{pid}.json"))
    }
}

fn read_record(path: &Path) -> Option<ProcessIdentity> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(error) => {
            tracing::warn!(path = %path.display(), error = %Chain(&error), "could not read a child record");
            return None;
        }
    };
    match serde_json::from_slice(&bytes) {
        Ok(identity) => Some(identity),
        Err(error) => {
            tracing::warn!(path = %path.display(), error = %Chain(&error), "ignoring an unreadable child record");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn stops_recorded_children() {
        let dir = tempfile::TempDir::new().unwrap();
        let registry = ChildRegistry::new(dir.path().to_owned());
        let mut child = cm_platform::spawn_std_child(Command::new("/bin/sleep").arg("30")).unwrap();
        registry.record(child.id());
        assert_eq!(registry.records().len(), 1);

        registry.stop_all(Duration::from_secs(3));
        child.wait().unwrap();
        assert!(registry.records().is_empty());
    }

    #[test]
    fn forgets_children_that_ended() {
        let dir = tempfile::TempDir::new().unwrap();
        let registry = ChildRegistry::new(dir.path().to_owned());
        registry.record(std::process::id());
        registry.forget(std::process::id());
        registry.forget(std::process::id());
        assert!(registry.records().is_empty());
    }
}
