//! The files in a connection's jobs folder: cm-hostctl's records (`ledger` there; its
//! `fixture.json` holds both sides to one form) and the daemon's notes beside them. All are
//! private, as commands and output may hold secrets.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::types::{JobOwner, is_record_name};

pub(super) const CONNECTION_FILE: &str = "connection.json";
/// Far more than a record holds, even with every output byte escaped.
const MAX_FILE_BYTES: u64 = 256 * 1024;
/// Most records read of one connection: the newest.
const MAX_RECORDS: usize = 512;
/// Most names looked at in one connection's folder, to sort for the newest.
const MAX_NAMES: usize = 16 * MAX_RECORDS;

/// Held while a record is read and written again by the daemon, and while one is removed: a
/// record forgotten meanwhile is not written back without its markers, which would tell its end
/// again. Only the daemon writes its own records, and only one daemon runs.
static CHANGING: Mutex<()> = Mutex::new(());

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum RecordKind {
    Run,
    Job,
    Detached,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ProcessMark {
    pub(super) pid: u32,
    /// Microseconds since the Unix epoch.
    pub(super) start_us: u64,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct End {
    /// Unix milliseconds.
    pub(super) ended_ms: u64,
    pub(super) code: Option<i32>,
    pub(super) signal: Option<i32>,
    pub(super) by_connection: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Record {
    pub(super) kind: RecordKind,
    pub(super) id: String,
    pub(super) pid: u32,
    pub(super) start_us: Option<u64>,
    pub(super) command: String,
    pub(super) cwd: String,
    pub(super) started_ms: u64,
    pub(super) log: Option<PathBuf>,
    pub(super) descendants: Vec<ProcessMark>,
    pub(super) output: String,
    pub(super) end: Option<End>,
    /// The command ended and its group was seen empty: its number may be another's now.
    #[serde(default)]
    pub(super) group_gone: bool,
}

impl Record {
    /// Whether what is in the group `pid` led can still be taken for this command's: not
    /// once it was seen empty, nor from before the daemon started, when this computer may
    /// have restarted.
    pub(super) fn owns_group(&self, daemon_started_ms: u64) -> bool {
        !self.group_gone && self.started_ms >= daemon_started_ms
    }

    /// Its log, while that is in the account's own folder, as cm-hostctl writes them, or the
    /// daemon's.
    pub(super) fn own_log(&self, folder: &Path) -> Option<&Path> {
        let logs = folder.parent().and_then(Path::parent)?.join("logs");
        self.log
            .as_deref()
            .filter(|log| log.parent() == Some(&*logs))
    }
}

/// What the daemon notes about a connection when it opens it.
#[derive(Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ConnectionNote {
    /// The Claude Code process that connected, by Linux's word.
    pub(super) caller_pid: Option<u32>,
    pub(super) session: Option<String>,
    pub(super) opened_ms: u64,
    pub(super) owner: Option<JobOwner>,
}

/// An empty file beside a record.
#[derive(Debug, Clone, Copy)]
pub(super) enum Marker {
    /// Its end was passed on.
    Reported,
    /// It was stopped through the daemon; cm-hostctl looks for it too (`Ledger::is_stopped`).
    Stopped,
}

impl Marker {
    fn extension(self) -> &'static str {
        match self {
            Self::Reported => "reported",
            Self::Stopped => "stopped",
        }
    }
}

pub(super) fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let mut bytes = Vec::new();
    cm_platform::open_without_links(path)
        .ok()?
        .take(MAX_FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

/// Replaces `path` at once, so a reader never sees half a file.
pub(super) fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let bytes = serde_json::to_vec(value).map_err(io::Error::other)?;
    let temporary = path.with_extension("daemon.tmp");
    write_private(&temporary, &bytes)?;
    fs::rename(&temporary, path)
}

fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    cm_platform::protect_private_file(path, &file)?;
    file.write_all(bytes)
}

/// Changes the record at `path` with `change` and writes it again, unless it is gone by then;
/// whether it was there.
#[cfg_attr(not(unix), allow(dead_code))]
pub(super) fn rewrite(path: &Path, change: impl FnOnce(&mut Record)) -> io::Result<bool> {
    let _changing = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(mut record) = read_json::<Record>(path) else {
        return Ok(false);
    };
    change(&mut record);
    write_json(path, &record)?;
    Ok(true)
}

pub(super) fn record_path(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.json"))
}

/// When a record's command started, all that is read of it to tell the newest.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    started_ms: u64,
}

/// The records of a connection, newest first by when their commands started, then by number.
/// Not by number alone: cm-hostctl names a detached command after its pid, which says nothing of
/// when it ran.
pub(super) fn records(folder: &Path) -> Vec<(String, Record)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<(u64, String)> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?.strip_suffix(".json")?;
            let number = name.get(1..)?.parse().ok()?;
            is_record_name(name).then(|| (number, name.to_owned()))
        })
        .take(MAX_NAMES)
        .collect();
    if names.len() > MAX_RECORDS {
        // Sorted before any are left out, so that those left out are the oldest.
        let mut dated: Vec<(u64, u64, String)> = names
            .into_iter()
            .map(|(number, name)| {
                let started = read_json::<Started>(&record_path(folder, &name));
                (
                    started.map_or(0, |started| started.started_ms),
                    number,
                    name,
                )
            })
            .collect();
        dated.sort_unstable_by(|first, second| second.cmp(first));
        dated.truncate(MAX_RECORDS);
        names = dated
            .into_iter()
            .map(|(_, number, name)| (number, name))
            .collect();
    }
    let mut found: Vec<(u64, String, Record)> = names
        .into_iter()
        .filter_map(|(number, name)| {
            let record = read_json(&record_path(folder, &name))?;
            Some((number, name, record))
        })
        .collect();
    found.sort_by(|(first_number, _, first), (second_number, _, second)| {
        (second.started_ms, second_number).cmp(&(first.started_ms, first_number))
    });
    found
        .into_iter()
        .map(|(_, name, record)| (name, record))
        .collect()
}

pub(super) fn has_marker(folder: &Path, name: &str, marker: Marker) -> bool {
    folder
        .join(format!("{name}.{}", marker.extension()))
        .exists()
}

/// When `marker` was last set, in Unix milliseconds.
pub(super) fn marked_ms(folder: &Path, name: &str, marker: Marker) -> Option<u64> {
    let marker = folder.join(format!("{name}.{}", marker.extension()));
    written_ms(&fs::metadata(marker).ok()?)
}

/// When a file was last written, in Unix milliseconds.
pub(super) fn written_ms(file: &fs::Metadata) -> Option<u64> {
    let since = file.modified().ok()?.duration_since(UNIX_EPOCH).ok()?;
    u64::try_from(since.as_millis()).ok()
}

pub(super) fn set_marker(folder: &Path, name: &str, marker: Marker) -> io::Result<()> {
    // Written, not just made: its time says when it was set last.
    let path = folder.join(format!("{name}.{}", marker.extension()));
    write_private(&path, b"1\n")
}

/// Notes beside a detached command's log that it was told to stop, as cm-hostctl does for
/// `job_signal`: each connection of the account reads there how it ended.
pub(super) fn note_told_to_stop(folder: &Path, record: &Record) {
    if record.kind == RecordKind::Detached
        && let Some(log) = record.own_log(folder)
        && let Err(error) = write_private(&log.with_extension("stop"), b"stop\n")
    {
        tracing::warn!(%error, "could not note that a detached host job was told to stop");
    }
}

pub(super) fn remove_record(folder: &Path, name: &str) {
    let _changing = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    for extension in [
        "json",
        Marker::Reported.extension(),
        Marker::Stopped.extension(),
    ] {
        let path = folder.join(format!("{name}.{extension}"));
        if let Err(error) = fs::remove_file(path)
            && error.kind() != io::ErrorKind::NotFound
        {
            tracing::warn!(error = %error, "could not remove a host job record");
        }
    }
}

#[cfg(test)]
#[path = "record_tests.rs"]
mod tests;
