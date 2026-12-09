//! Commands the daemon starts itself, for crew members whose own commands run on this computer:
//! apart from the member's turn and its process group, recorded as cm-hostctl records a detached
//! command, so that they are listed, reported, waited for and stopped like one.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use cm_platform::ProcessIdentity;

use super::record::{
    CONNECTION_FILE, ConnectionNote, Marker, Record, RecordKind, has_marker, read_json,
    record_path, records, write_json,
};
use super::types::{HostJob, JobOwner, is_connection_id};
use super::{Folder, HostJobs, now_ms, subfolders};

/// Most commands of one owner running at once, with those that ended but left something
/// running.
pub(crate) const MAX_OWN_RUNNING: usize = 8;
/// Commands of one owner kept, newest first, as cm-hostctl keeps its detached ones: older ones
/// that ended are forgotten with their logs.
const MAX_OWN_KEPT: usize = 50;

/// Records the exit code beside the log, as cm-hostctl's detached wrapper does: signals reach
/// the command as usual, and the wrapper stays to write how it ended.
#[cfg(unix)]
const WRAPPER: &str = r#"out=$1; shift
trap ':' INT TERM HUP
exec 3>&2 2>/dev/null
"$@" 2>&3 3>&-
code=$?
umask 077
printf '%s\n' "$code" > "$out.tmp" && mv -f "$out.tmp" "$out"
exit "$code""#;

pub(crate) struct OwnStart {
    pub(crate) owner: JobOwner,
    /// Never log it.
    pub(crate) command: String,
    pub(crate) cwd: PathBuf,
    /// The whole environment; values may be secrets.
    #[cfg_attr(not(unix), allow(dead_code))]
    pub(crate) env: Vec<(String, String)>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum OwnStartError {
    #[error("Claude Manager has no folder for jobs")]
    NoFolder,
    #[error("{0} of your jobs run, the most at once")]
    TooMany(usize),
    #[cfg(not(unix))]
    #[error("background jobs are not available on this system")]
    Unsupported,
    #[error("the job could not start: {0}")]
    Io(#[from] io::Error),
}

impl HostJobs {
    /// Starts `start.command` in its own process group, its output in a private log.
    pub(crate) async fn start_own(
        self: &std::sync::Arc<Self>,
        start: OwnStart,
    ) -> Result<HostJob, OwnStartError> {
        self.recover().await;
        self.blocking(move |jobs| jobs.start_own_now(start))
            .await
            .unwrap_or(Err(OwnStartError::NoFolder))
    }

    fn start_own_now(&self, start: OwnStart) -> Result<HostJob, OwnStartError> {
        let own = self.own.as_ref().ok_or(OwnStartError::NoFolder)?;
        let _starting = self.starting.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(folder) = owned_by(own, &start.owner) {
            let running = records(&folder.path)
                .iter()
                .filter(|(name, record)| self.describe_in(&folder, name, record).is_active())
                .count();
            if running >= MAX_OWN_RUNNING {
                return Err(OwnStartError::TooMany(running));
            }
        }
        let (folder, name, record) = {
            // Held while the folder is made and its first record written, so that it is never
            // removed as an ended connection's.
            let _live = self.lock();
            let folder = match owned_by(own, &start.owner) {
                Some(folder) => folder,
                None => new_folder(own, &start.owner)?,
            };
            let logs = own.join("logs");
            cm_platform::create_private_dir(&logs).map_err(io::Error::other)?;
            let name = next_name(&folder.path);
            let started_ms = now_ms();
            let short = folder.connection.get(..8).unwrap_or_default();
            let log = logs.join(format!("{started_ms}-{short}-{name}.log"));
            let (pid, child) = spawn(&start, &log)?;
            let start_us = ProcessIdentity::of(pid)
                .ok()
                .flatten()
                .map(|identity| identity.start_time_us);
            let record = Record {
                kind: RecordKind::Detached,
                id: name.clone(),
                pid,
                start_us,
                command: start.command,
                cwd: start.cwd.display().to_string(),
                started_ms,
                log: Some(log),
                descendants: Vec::new(),
                output: String::new(),
                end: None,
                group_gone: false,
            };
            let path = record_path(&folder.path, &name);
            let written = write_json(&path, &record);
            // Reaped as it ends, whatever was written; a daemon that ends first leaves it running.
            follow(path, child, pid, start_us);
            written?;
            (folder, name, record)
        };
        self.forget_old(&folder, own);
        Ok(self.describe_in(&folder, &name, &record))
    }

    /// Forgets the owner's oldest commands past [`MAX_OWN_KEPT`], with their logs, once nothing
    /// of them runs and their end was passed on.
    fn forget_old(&self, folder: &Folder, own: &Path) {
        let mut kept = records(&folder.path);
        kept.sort_by_key(|(name, _)| std::cmp::Reverse(number_of(name)));
        for (name, record) in kept.iter().skip(MAX_OWN_KEPT) {
            let job = self.describe_in(folder, name, record);
            if !job.is_active() && has_marker(&folder.path, name, Marker::Reported) {
                super::record::remove_record(&folder.path, name);
                remove_log(own, record);
            }
        }
    }
}

/// Removes the log and exit code of one of the daemon's own commands: only in its logs folder.
pub(super) fn remove_log(own: &Path, record: &Record) {
    let Some(log) = &record.log else {
        return;
    };
    let logs = own.join("logs");
    if log.parent() != Some(logs.as_path()) || log.extension().is_none_or(|kind| kind != "log") {
        return;
    }
    for path in [log.clone(), log.with_extension("exit")] {
        if let Err(error) = fs::remove_file(&path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(%error, "could not remove the log of a member's job");
        }
    }
}

/// `7` of `d7`.
fn number_of(name: &str) -> u64 {
    name.get(1..)
        .and_then(|number| number.parse().ok())
        .unwrap_or(0)
}

/// The daemon's own connection folders.
pub(super) fn folders(own: &Path) -> Vec<Folder> {
    subfolders(&own.join("jobs"))
        .into_iter()
        .filter(|(name, _)| is_connection_id(name))
        .map(|(connection, path)| Folder {
            instance: None,
            connection,
            path,
        })
        .collect()
}

fn owned_by(own: &Path, owner: &JobOwner) -> Option<Folder> {
    folders(own).into_iter().find(|folder| {
        let note: Option<ConnectionNote> = read_json(&folder.path.join(CONNECTION_FILE));
        note.and_then(|note| note.owner).as_ref() == Some(owner)
    })
}

fn new_folder(own: &Path, owner: &JobOwner) -> io::Result<Folder> {
    let connection = uuid::Uuid::now_v7().to_string();
    let path = own.join("jobs").join(&connection);
    cm_platform::create_private_dir(&path).map_err(io::Error::other)?;
    let note = ConnectionNote {
        opened_ms: now_ms(),
        owner: Some(owner.clone()),
        ..ConnectionNote::default()
    };
    write_json(&path.join(CONNECTION_FILE), &note)?;
    Ok(Folder {
        instance: None,
        connection,
        path,
    })
}

/// `d1`, `d2`, …: one more than any the folder has, so that a name is never taken twice.
fn next_name(folder: &Path) -> String {
    let highest = fs::read_dir(folder)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?;
            let stem = name.split('.').next()?;
            stem.strip_prefix('d')?.parse::<u64>().ok()
        })
        .max()
        .unwrap_or(0);
    format!("d{}", highest.saturating_add(1))
}

#[cfg(unix)]
fn spawn(start: &OwnStart, log: &Path) -> Result<(u32, std::process::Child), OwnStartError> {
    use std::fs::OpenOptions;
    use std::os::unix::fs::OpenOptionsExt;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let output = OpenOptions::new()
        .create_new(true)
        .append(true)
        .mode(0o600)
        .open(log)?;
    let shell = if cfg!(target_os = "macos") {
        "/bin/zsh"
    } else {
        "/bin/sh"
    };
    let mut command = Command::new("/bin/sh");
    command
        .arg("-c")
        .arg(WRAPPER)
        .arg("cm-job")
        .arg(log.with_extension("exit"))
        .arg(shell)
        .arg("-c")
        .arg(&start.command)
        .current_dir(&start.cwd)
        .env_clear()
        .envs(start.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(output.try_clone()?)
        .stderr(output)
        .process_group(0);
    let child = cm_platform::spawn_std_child(&mut command)?;
    Ok((child.id(), child))
}

#[cfg(not(unix))]
fn spawn(_start: &OwnStart, _log: &Path) -> Result<(u32, std::process::Child), OwnStartError> {
    Err(OwnStartError::Unsupported)
}

/// Follows what the shell `pid` starts, which leads its group, noting it in its record.
#[cfg(unix)]
fn follow(record: PathBuf, child: std::process::Child, pid: u32, start_us: Option<u64>) {
    use super::own_follow::{Following, follow};

    follow(Following {
        record,
        child: Some(child),
        // Its number stays its while it is not reaped, so its group is known even when it
        // ended before it could be looked at.
        leader: Some(cm_platform::ProcessMark {
            pid,
            start_us: start_us.unwrap_or(0),
        }),
        noted: Vec::new(),
        knows_group: true,
    });
}

#[cfg(not(unix))]
fn follow(_record: PathBuf, _child: std::process::Child, _pid: u32, _start_us: Option<u64>) {}

#[cfg(all(test, unix))]
#[path = "own_tests.rs"]
mod tests;
