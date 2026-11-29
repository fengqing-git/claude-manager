//! A note the daemon keeps while it is inside a keychain call. On macOS such a call can wait
//! for the person to answer a prompt: the app signs with a certificate that has no Team ID, so
//! after every update macOS asks again before the new program may read each item. A daemon
//! still starting has no socket yet, so the app reads the note to tell the person to answer
//! the prompt instead of offering to restart a daemon that is only waiting.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use crate::Paths;
use crate::daemon_process::recorded_daemon_pid;
use crate::private_file::open_without_links;

/// A keychain call that has lasted this long is taken to wait for the person: one that needs
/// no answer takes milliseconds.
pub const KEYCHAIN_PROMPT_AFTER: Duration = Duration::from_millis(1500);
/// A process id and a line end; anything longer is not a note.
const MAX_NOTE_BYTES: u64 = 16;

/// Keeps `run/keychain-wait`, holding this process's id, while any keychain call runs.
#[derive(Debug, Clone)]
pub struct KeychainWait {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    path: PathBuf,
    calls: Mutex<usize>,
}

impl KeychainWait {
    /// Leaves an existing note alone: it may be the running daemon's, and a second copy that is
    /// about to find the folder taken builds one of these too. A note a crashed daemon left
    /// names a process that no longer holds the folder, so [`keychain_wait`] ignores it.
    pub fn new(path: PathBuf) -> Self {
        Self {
            inner: Arc::new(Inner {
                path,
                calls: Mutex::new(0),
            }),
        }
    }

    /// Runs `call` with the note in place; calls at the same time share one note.
    pub fn during<T>(&self, call: impl FnOnce() -> T) -> T {
        let _noted = self.begin();
        call()
    }

    fn begin(&self) -> Noted<'_> {
        let mut calls = self.calls();
        if *calls == 0
            && let Err(error) = fs::write(&self.inner.path, format!("{}\n", std::process::id()))
        {
            tracing::debug!(%error, "could not note a keychain call");
        }
        *calls += 1;
        Noted(self)
    }

    fn calls(&self) -> std::sync::MutexGuard<'_, usize> {
        self.inner
            .calls
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// One call in progress; the last to end removes the note.
struct Noted<'a>(&'a KeychainWait);

impl Drop for Noted<'_> {
    fn drop(&mut self) {
        let mut calls = self.0.calls();
        *calls = calls.saturating_sub(1);
        if *calls == 0 {
            remove(&self.0.inner.path);
        }
    }
}

fn remove(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => tracing::debug!(%error, "could not remove the keychain call note"),
    }
}

/// How long the daemon holding `paths`' folder has been inside a keychain call, once that is
/// longer than [`KEYCHAIN_PROMPT_AFTER`]: most likely it waits for the person to answer a
/// macOS prompt. `None` otherwise, and for a note left by a process that no longer holds the
/// folder.
pub fn keychain_wait(paths: &Paths) -> io::Result<Option<Duration>> {
    let Some((pid, written)) = read_note(&paths.keychain_wait_file())? else {
        return Ok(None);
    };
    let waited = SystemTime::now()
        .duration_since(written)
        .unwrap_or_default();
    if waited < KEYCHAIN_PROMPT_AFTER {
        return Ok(None);
    }
    Ok((recorded_daemon_pid(paths)? == Some(pid)).then_some(waited))
}

fn read_note(path: &Path) -> io::Result<Option<(u32, SystemTime)>> {
    let file = match open_without_links(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let written = file.metadata()?.modified()?;
    let mut text = String::new();
    file.take(MAX_NOTE_BYTES + 1).read_to_string(&mut text)?;
    if text.len() as u64 > MAX_NOTE_BYTES {
        return Ok(None);
    }
    Ok(text
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|pid| *pid > 0)
        .map(|pid| (pid, written)))
}

#[cfg(test)]
mod tests {
    use std::fs::File;

    use cm_model::Profile;

    use super::*;
    use crate::SingleInstanceLock;

    fn paths(dir: &tempfile::TempDir) -> Paths {
        let paths = Paths::with_root(Profile::Dev, dir.path().join("data"));
        fs::create_dir_all(paths.run_dir()).unwrap();
        paths
    }

    fn age(path: &Path, by: Duration) {
        File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(SystemTime::now() - by)
            .unwrap();
    }

    #[test]
    fn notes_a_call_only_while_it_runs() {
        let dir = tempfile::TempDir::new().unwrap();
        let paths = paths(&dir);
        let note = paths.keychain_wait_file();
        fs::write(&note, "4242\n").unwrap();
        let wait = KeychainWait::new(note.clone());
        assert!(note.exists(), "another process's note is left alone");

        let inside = wait.during(|| fs::read_to_string(&note).unwrap());
        assert_eq!(inside.trim(), std::process::id().to_string());
        assert!(!note.exists());

        let other = wait.clone();
        wait.during(|| {
            other.during(|| assert!(note.exists()));
            assert!(note.exists(), "the outer call still runs");
        });
        assert!(!note.exists());

        let caught = std::panic::catch_unwind(|| wait.during(|| panic!("the call failed")));
        assert!(caught.is_err());
        assert!(!note.exists(), "a call that panics ends its note");
    }

    #[test]
    fn says_the_daemon_waits_only_for_its_own_long_call() {
        let dir = tempfile::TempDir::new().unwrap();
        let paths = paths(&dir);
        let note = paths.keychain_wait_file();
        assert_eq!(keychain_wait(&paths).unwrap(), None);

        fs::write(paths.pid_file(), "4242\n").unwrap();
        let _lock = SingleInstanceLock::try_acquire(&paths.lock_file())
            .unwrap()
            .unwrap();
        fs::write(&note, "4242\n").unwrap();
        assert_eq!(keychain_wait(&paths).unwrap(), None, "a call just begun");

        age(&note, Duration::from_secs(5));
        let waited = keychain_wait(&paths).unwrap().expect("a long call");
        assert!(waited >= Duration::from_secs(5));

        fs::write(&note, "4243\n").unwrap();
        age(&note, Duration::from_secs(5));
        assert_eq!(
            keychain_wait(&paths).unwrap(),
            None,
            "another process's note"
        );

        for garbage in ["", "0", "pid", &"9".repeat(40)] {
            fs::write(&note, garbage).unwrap();
            age(&note, Duration::from_secs(5));
            assert_eq!(keychain_wait(&paths).unwrap(), None, "{garbage:?}");
        }
    }

    #[test]
    fn ignores_a_note_once_nobody_holds_the_folder() {
        let dir = tempfile::TempDir::new().unwrap();
        let paths = paths(&dir);
        fs::write(paths.pid_file(), "4242\n").unwrap();
        fs::write(paths.keychain_wait_file(), "4242\n").unwrap();
        age(&paths.keychain_wait_file(), Duration::from_secs(5));
        assert_eq!(keychain_wait(&paths).unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_a_linked_note() {
        let dir = tempfile::TempDir::new().unwrap();
        let paths = paths(&dir);
        fs::write(paths.pid_file(), "4242\n").unwrap();
        let _lock = SingleInstanceLock::try_acquire(&paths.lock_file())
            .unwrap()
            .unwrap();
        let elsewhere = dir.path().join("elsewhere");
        fs::write(&elsewhere, "4242\n").unwrap();
        age(&elsewhere, Duration::from_secs(5));
        std::os::unix::fs::symlink(&elsewhere, paths.keychain_wait_file()).unwrap();
        assert!(!matches!(keychain_wait(&paths), Ok(Some(_))));
    }
}
