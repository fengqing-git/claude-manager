//! Records of this connection's commands, one private file each in the folder the daemon gave.
//! They may hold secrets, so only the user can read them and nothing of them is logged.

mod record;

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

#[cfg(test)]
pub(crate) use record::sample;
pub(crate) use record::{End, Kind, MAX_COMMAND_CHARS, OUTPUT_BYTES, ProcessMark, Record};

/// A command that ends within this of the daemon stopping it does so because of it. One that could
/// not be stopped, as another user's cannot, goes on, and ends in its own way.
const HEEDS_WITHIN_MS: u128 = 30_000;

#[derive(Debug)]
pub(crate) struct Ledger {
    folder: PathBuf,
    records: Mutex<HashMap<String, Record>>,
}

impl Ledger {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self {
            folder,
            records: Mutex::default(),
        }
    }

    pub(crate) fn add(&self, name: &str, record: Record) {
        let mut records = self.lock();
        self.write(name, &record);
        records.insert(name.to_owned(), record);
    }

    /// Changes a record, writing it when `change` says it differs.
    pub(crate) fn change(&self, name: &str, change: impl FnOnce(&mut Record) -> bool) {
        let mut records = self.lock();
        if let Some(record) = records.get_mut(name)
            && change(record)
        {
            self.write(name, record);
        }
    }

    pub(crate) fn remove(&self, name: &str) {
        self.lock().remove(name);
        if let Err(error) = fs::remove_file(self.path(name))
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "could not remove a command record");
        }
    }

    /// Whether the daemon stopped the command: it notes that beside the record first
    /// (`mcp/host_jobs/record.rs`). Of one that had ended by then it only stopped what was left.
    pub(crate) fn is_stopped(&self, name: &str) -> bool {
        let note = self.folder.join(format!("{name}.stopped"));
        let Ok(stopped) = fs::metadata(note).and_then(|note| note.modified()) else {
            return false;
        };
        let millis = |at: SystemTime| {
            at.duration_since(UNIX_EPOCH)
                .map_or(0, |since| since.as_millis())
        };
        let records = self.lock();
        let end = records.get(name).and_then(|record| record.end.as_ref());
        // Its end is noted a moment after it ended.
        let ended = end.map_or_else(|| millis(SystemTime::now()), |end| end.ended_ms.into());
        ended
            .checked_sub(millis(stopped))
            .is_some_and(|after| after <= HEEDS_WITHIN_MS)
    }

    fn write(&self, name: &str, record: &Record) {
        if let Err(error) = write_private(&self.folder, &self.path(name), record) {
            tracing::warn!(%error, "could not record a command");
        }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.join(format!("{name}.json"))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Record>> {
        self.records.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Replaces `path` at once, so a reader never sees half a record.
fn write_private(folder: &Path, path: &Path, record: &Record) -> io::Result<()> {
    let bytes = serde_json::to_vec(record).map_err(io::Error::other)?;
    cm_platform::create_private_dir(folder).map_err(io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    let mut file = create_private(&temporary)?;
    file.write_all(&bytes)?;
    drop(file);
    fs::rename(&temporary, path)
}

fn create_private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let file = options.open(path)?;
    cm_platform::protect_private_file(path, &file)?;
    Ok(file)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn writes_private_files_that_change_and_go() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("jobs").join("c1");
        let ledger = Ledger::new(folder.clone());
        ledger.add("j1", sample());
        let path = folder.join("j1.json");
        let read = || serde_json::from_slice::<Record>(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(read(), sample());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode(&path), 0o600);
            assert_eq!(mode(&folder), 0o700);
        }
        ledger.change("j1", |record| {
            record.output.push_str("more\n");
            true
        });
        assert!(read().output.ends_with("more\n"));
        ledger.change("missing", |_| panic!("no such record"));
        ledger.remove("j1");
        ledger.remove("j1");
        assert!(!path.exists());
    }

    /// The daemon's reader is tested against the same file.
    #[test]
    fn writes_what_the_daemon_reads() {
        let written = serde_json::to_value(sample()).unwrap();
        let shared: serde_json::Value = serde_json::from_str(include_str!("fixture.json")).unwrap();
        assert_eq!(written, shared);
    }
}
