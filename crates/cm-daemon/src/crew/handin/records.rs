//! What the running hand-in commands started, noted on disk while they run: a daemon that
//! crashed leaves them running, and the next one ends them.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use cm_platform::{ProcessMark, ProcessTree};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Longest note read; far more than [`ProcessTree`] follows takes.
const MAX_BYTES: u64 = 64 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Record {
    leader: Option<ProcessMark>,
    processes: Vec<ProcessMark>,
}

/// The notes of one run of the daemon; without a folder nothing is noted. Their names start with
/// the run's own id.
pub(super) struct Records {
    folder: Option<PathBuf>,
    run: String,
}

impl Default for Records {
    fn default() -> Self {
        Self {
            folder: None,
            run: Uuid::new_v4().simple().to_string(),
        }
    }
}

impl Records {
    pub(super) fn in_folder(folder: PathBuf) -> Self {
        Self {
            folder: Some(folder),
            ..Self::default()
        }
    }

    /// Where one command that just started is noted.
    pub(super) fn note(&self) -> Option<Note> {
        let folder = self.folder.as_ref()?;
        let name = format!("{}-{}.json", self.run, Uuid::new_v4().simple());
        Some(Note(folder.join(name)))
    }

    /// Ends what the commands of earlier runs left running. Blocks.
    pub(super) fn end_left(&self) {
        let Some(entries) = self
            .folder
            .as_ref()
            .and_then(|folder| fs::read_dir(folder).ok())
        else {
            return;
        };
        for entry in entries.flatten() {
            if entry.file_name().to_string_lossy().starts_with(&self.run) {
                continue;
            }
            let path = entry.path();
            if let Some(record) = read(&path) {
                ProcessTree::noted(record.leader, record.processes).kill();
            }
            if let Err(error) = fs::remove_file(&path) {
                tracing::warn!(%error, "could not remove the note of a hand-in command");
            }
        }
    }
}

/// The note of one running command.
pub(super) struct Note(PathBuf);

impl Note {
    /// Notes what is seen of it now. A failure only means a crash would leave it running.
    pub(super) fn keep(&self, tree: &ProcessTree) {
        let record = Record {
            leader: tree.leader(),
            processes: tree.marks().to_vec(),
        };
        if let Err(error) = write(&self.0, &record) {
            tracing::warn!(%error, "could not note what a hand-in command started");
        }
    }

    pub(super) fn remove(self) {
        // One that was never written is not there.
        let _ = fs::remove_file(self.0);
    }
}

/// Nothing for what is no note, such as one half written when the daemon crashed.
fn read(path: &Path) -> Option<Record> {
    if path.extension()? != "json" {
        return None;
    }
    let mut bytes = Vec::new();
    cm_platform::open_without_links(path)
        .ok()?
        .take(MAX_BYTES)
        .read_to_end(&mut bytes)
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Replaces the note at once, so that a crash never leaves half of one in its place.
fn write(path: &Path, record: &Record) -> io::Result<()> {
    let bytes = serde_json::to_vec(record).map_err(io::Error::other)?;
    if let Some(folder) = path.parent() {
        cm_platform::create_private_dir(folder).map_err(io::Error::other)?;
    }
    let temporary = path.with_extension("tmp");
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&temporary)?;
    file.write_all(&bytes)?;
    fs::rename(&temporary, path)
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::CommandExt;
    use std::process::Command;
    use std::time::Duration;

    use cm_platform::ProcessIdentity;

    use super::*;

    fn spawn(script: &str) -> std::process::Child {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]).process_group(0);
        cm_platform::spawn_std_child(&mut command).unwrap()
    }

    fn wait_for(mut is_done: impl FnMut() -> bool) {
        for _ in 0..500 {
            if is_done() {
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out");
    }

    #[test]
    fn what_an_earlier_run_left_is_ended() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("runs");
        // As a command of a daemon that then crashes: a child in a session of its own too.
        let mut shell = spawn(
            "/usr/bin/perl -MPOSIX -e 'POSIX::setsid(); sleep 30' >/dev/null 2>&1 & sleep 30",
        );
        let earlier = Records::in_folder(folder.clone());
        let mut tree = ProcessTree::of(shell.id());
        wait_for(|| {
            tree.follow();
            tree.marks().iter().any(|mark| {
                ProcessIdentity::of(mark.pid)
                    .ok()
                    .flatten()
                    .is_some_and(|found| found.process_group != shell.id())
            })
        });
        earlier.note().unwrap().keep(&tree);
        let left: Vec<ProcessMark> = tree.marks().to_vec();

        // Its own are left to it.
        earlier.end_left();
        assert!(left.iter().all(|mark| mark.is_running()), "{left:?}");

        Records::in_folder(folder.clone()).end_left();
        shell.wait().unwrap();
        wait_for(|| left.iter().all(|mark| !mark.is_running()));
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
    }

    #[test]
    fn a_number_that_another_process_took_is_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().to_path_buf();
        let mut sleeper = spawn("sleep 30");
        let mark = ProcessMark::of(sleeper.id()).unwrap();
        let before = ProcessMark {
            start_us: mark.start_us - 1,
            ..mark
        };
        let record = Record {
            leader: Some(before),
            processes: vec![before],
        };
        write(&folder.join("0-0.json"), &record).unwrap();
        fs::write(folder.join("0-1.tmp"), "{").unwrap();

        Records::in_folder(folder.clone()).end_left();
        std::thread::sleep(Duration::from_millis(200));
        assert!(sleeper.try_wait().unwrap().is_none(), "left alone");
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
        sleeper.kill().unwrap();
        sleeper.wait().unwrap();
    }
}
