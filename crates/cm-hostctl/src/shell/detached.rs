//! Commands started to outlive the connection. Their output goes to a file in the account's
//! state folder, listed there so later connections can still read and stop them, and their
//! exit code to a file beside it; another there tells when it was last told to stop.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use super::command::Priority;
use super::command::is_alive;
#[cfg(unix)]
use super::command::spawn_shell;
use super::log::{Chunk, decode_whole};
use super::recording::start_of;
use super::wrapper::detached_command;

/// Entries kept in the list, newest last; older ones are forgotten with their logs.
const MAX_ENTRIES: usize = 50;
/// Keeps the logs of commands started within one second apart.
static LOGS: AtomicU32 = AtomicU32::new(0);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Detached {
    pub(crate) pid: u32,
    pub(crate) command: String,
    pub(crate) log: PathBuf,
    /// Seconds since the Unix epoch.
    pub(crate) started: u64,
    /// When the process started, to tell it from a later one with its pid.
    #[serde(default)]
    pub(crate) start_us: Option<u64>,
}

impl Detached {
    pub(crate) fn exit_file(&self) -> PathBuf {
        self.log.with_extension("exit")
    }

    fn stop_file(&self) -> PathBuf {
        self.log.with_extension("stop")
    }

    /// Any connection may ask later how it ended, so this is kept on disk.
    pub(crate) fn note_told_to_stop(&self) {
        if let Err(error) = fs::write(self.stop_file(), "stop\n") {
            tracing::warn!(%error, "could not note that a detached job was told to stop");
        }
    }

    /// How long after it was last told to stop it ended; `None` if it never was.
    pub(crate) fn ended_after_told_to_stop(&self) -> Option<Duration> {
        let written = |file: PathBuf| fs::metadata(file)?.modified();
        let told = written(self.stop_file()).ok()?;
        let ended = written(self.exit_file()).ok()?;
        Some(ended.duration_since(told).unwrap_or_default())
    }

    /// Whether it still runs, and not just a later process with its pid.
    pub(crate) fn is_running(&self) -> bool {
        match self.start_us {
            Some(start) => start_of(self.pid) == Some(start),
            None => is_alive(self.pid),
        }
    }

    /// The exit code, once it ended by itself or its command was stopped.
    pub(crate) fn exit_code(&self) -> Option<i32> {
        let mut text = String::new();
        File::open(self.exit_file())
            .ok()?
            .take(32)
            .read_to_string(&mut text)
            .ok()?;
        text.trim().parse().ok()
    }
}

#[derive(Debug, Clone)]
pub(crate) struct DetachedStore {
    folder: PathBuf,
}

impl DetachedStore {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub(crate) fn list(&self) -> Vec<Detached> {
        fs::read(self.list_path())
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or_default()
    }

    pub(crate) fn find(&self, pid: u32) -> Option<Detached> {
        self.list().into_iter().find(|entry| entry.pid == pid)
    }

    /// Starts `script` in its own process group (Unix) or outside our job (Windows), with
    /// output appended to a new log, and records it.
    pub(crate) fn start(
        &self,
        script: &str,
        cwd: &Path,
        env: &[(String, String)],
        priority: Priority,
    ) -> io::Result<Detached> {
        let logs = self.folder.join("logs");
        cm_platform::create_private_dir(&logs).map_err(io::Error::other)?;
        let started = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |elapsed| elapsed.as_secs());
        let number = LOGS.fetch_add(1, Ordering::Relaxed);
        let log = logs.join(format!("{started}-{}-{number}.log", std::process::id()));
        let file = OpenOptions::new().create(true).append(true).open(&log)?;
        let command = detached_command(script, env, priority, &log.with_extension("exit"));
        let pid = spawn(command, cwd, priority, file)?;
        let entry = Detached {
            pid,
            command: script.to_owned(),
            log,
            started,
            start_us: start_of(pid),
        };
        self.save_with(entry.clone())?;
        Ok(entry)
    }

    fn save_with(&self, entry: Detached) -> io::Result<()> {
        let mut entries = self.list();
        entries.push(entry);
        let excess = entries.len().saturating_sub(MAX_ENTRIES);
        for old in entries.drain(..excess) {
            if !old.is_running() {
                let _ = fs::remove_file(&old.log);
                let _ = fs::remove_file(old.exit_file());
                let _ = fs::remove_file(old.stop_file());
            }
        }
        let bytes = serde_json::to_vec_pretty(&entries).map_err(io::Error::other)?;
        let temporary = self.folder.join("detached.json.tmp");
        fs::write(&temporary, bytes)?;
        fs::rename(&temporary, self.list_path())
    }

    fn list_path(&self) -> PathBuf {
        self.folder.join("detached.json")
    }
}

/// Up to `max_bytes` of a detached command's log from `offset`.
pub(crate) fn read_log(path: &Path, offset: u64, max_bytes: usize) -> io::Result<Chunk> {
    let mut file = File::open(path)?;
    let length = file.metadata()?.len();
    let from = offset.min(length);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::new();
    file.take(max_bytes as u64).read_to_end(&mut bytes)?;
    let has_more = from + (bytes.len() as u64) < length;
    let (text, used) = decode_whole(&bytes, has_more);
    Ok(Chunk {
        text,
        next: from + used as u64,
        skipped: 0,
    })
}

#[cfg(unix)]
fn spawn(
    mut command: tokio::process::Command,
    cwd: &Path,
    priority: Priority,
    log: File,
) -> io::Result<u32> {
    command
        .current_dir(cwd)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .process_group(0);
    let mut child = spawn_shell(&mut command, priority)?;
    let pid = child
        .id()
        .ok_or_else(|| io::Error::other("the command exited before it started"))?;
    // Reap it while we live; afterwards it belongs to launchd.
    tokio::spawn(async move {
        let _ = child.wait().await;
    });
    Ok(pid)
}

#[cfg(windows)]
#[allow(clippy::disallowed_methods)] // Must not join cm_platform's kill-on-close job: it outlives us.
fn spawn(
    command: tokio::process::Command,
    cwd: &Path,
    priority: Priority,
    log: File,
) -> io::Result<u32> {
    use std::os::windows::process::CommandExt;

    const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

    let class = match priority {
        Priority::Normal => 0,
        Priority::Low => BELOW_NORMAL_PRIORITY_CLASS,
    };
    let mut command = command.into_std();
    command.current_dir(cwd).stdin(Stdio::null());
    let mut start = |flags: u32| -> io::Result<std::process::Child> {
        command
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?)
            .creation_flags(flags | class)
            .spawn()
    };
    let detached = CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB;
    let child = match start(detached) {
        Ok(child) => child,
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            tracing::warn!(
                "the job does not allow breakaway; the command ends with the connection"
            );
            start(CREATE_NEW_PROCESS_GROUP | CREATE_NO_WINDOW)?
        }
        Err(error) => return Err(error),
    };
    Ok(child.id())
}

#[cfg(all(test, unix))]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn outlives_the_caller_and_can_be_found_and_read_later() {
        let state = tempfile::tempdir().unwrap();
        let store = DetachedStore::new(state.path().to_owned());
        let entry = store
            .start(
                "echo first; until [ -e go ]; do sleep 0.05; done; echo second",
                state.path(),
                &[],
                Priority::Normal,
            )
            .unwrap();
        let again = DetachedStore::new(state.path().to_owned());
        assert_eq!(again.find(entry.pid), Some(entry.clone()));
        assert!(entry.is_running());
        assert_eq!(entry.exit_code(), None);
        std::fs::write(state.path().join("go"), "").unwrap();
        assert_eq!(ended(&entry).await, Some(0));
        let chunk = read_log(&entry.log, 0, 1024).unwrap();
        assert_eq!(chunk.text, "first\nsecond\n");
        let rest = read_log(&entry.log, chunk.next, 1024).unwrap();
        assert_eq!(rest.text, "");
        assert!(!entry.is_running());
    }

    /// Waits up to a minute, as long as a busy computer may take.
    async fn until(is_so: impl Fn() -> bool) {
        for _ in 0..3000 {
            if is_so() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("not in time");
    }

    async fn ended(entry: &Detached) -> Option<i32> {
        until(|| !entry.is_running()).await;
        entry.exit_code()
    }

    #[tokio::test]
    async fn records_the_exit_code_also_when_stopped() {
        let state = tempfile::tempdir().unwrap();
        let store = DetachedStore::new(state.path().to_owned());
        let failing = store
            .start("exit 7", state.path(), &[], Priority::Low)
            .unwrap();
        assert_eq!(ended(&failing).await, Some(7));
        let stopped = store
            .start(
                "echo up; sleep 300; echo late",
                state.path(),
                &[],
                Priority::Normal,
            )
            .unwrap();
        let said = || read_log(&stopped.log, 0, 1024).unwrap().text;
        until(|| said() == "up\n").await;
        crate::shell::command::kill_tree(stopped.pid, false);
        assert_eq!(ended(&stopped).await, Some(128 + 15));
        assert_eq!(said(), "up\n");
        assert_ne!(failing.log, stopped.log);
    }
}
