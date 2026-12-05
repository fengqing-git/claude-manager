//! The files in a connection's jobs folder: cm-hostctl's records (`ledger` there; its
//! `fixture.json` holds both sides to one form) and the daemon's notes beside them. All are
//! private, as commands and output may hold secrets.

use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use super::types::{JobOwner, is_record_name};

pub(super) const CONNECTION_FILE: &str = "connection.json";
/// Far more than a record holds, even with every output byte escaped.
const MAX_FILE_BYTES: u64 = 256 * 1024;
/// Most records read of one connection.
const MAX_RECORDS: usize = 512;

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
    /// It was stopped through the daemon.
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

pub(super) fn record_path(folder: &Path, name: &str) -> PathBuf {
    folder.join(format!("{name}.json"))
}

/// The records of a connection, by name.
pub(super) fn records(folder: &Path) -> Vec<(String, Record)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name();
            let name = name.to_str()?.strip_suffix(".json")?;
            is_record_name(name).then(|| name.to_owned())
        })
        .take(MAX_RECORDS)
        .collect();
    names.sort_unstable();
    names
        .into_iter()
        .filter_map(|name| {
            let record = read_json(&record_path(folder, &name))?;
            Some((name, record))
        })
        .collect()
}

pub(super) fn has_marker(folder: &Path, name: &str, marker: Marker) -> bool {
    folder
        .join(format!("{name}.{}", marker.extension()))
        .exists()
}

pub(super) fn set_marker(folder: &Path, name: &str, marker: Marker) -> io::Result<()> {
    write_private(&folder.join(format!("{name}.{}", marker.extension())), &[])
}

pub(super) fn remove_record(folder: &Path, name: &str) {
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
