//! What goes into a command's record (see [`crate::ledger`]).

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use cm_platform::ProcessIdentity;

use super::log::OutputLog;
use super::run::Exit;
use crate::ledger::{End, Kind, MAX_COMMAND_CHARS, Record};

/// What a started command is, for its record.
pub(crate) struct Started {
    pub(crate) kind: Kind,
    /// The job id; `run` calls have none.
    pub(crate) id: Option<String>,
    /// Empty for `run`.
    pub(crate) command: String,
    pub(crate) cwd: PathBuf,
    pub(crate) output: Option<Arc<Mutex<OutputLog>>>,
}

pub(super) fn record_of(
    started: &Started,
    pid: u32,
    start_us: Option<u64>,
    started_ms: u64,
) -> Record {
    Record {
        kind: started.kind,
        id: started.id.clone().unwrap_or_default(),
        pid,
        start_us,
        command: started.command.chars().take(MAX_COMMAND_CHARS).collect(),
        cwd: started.cwd.to_string_lossy().into_owned(),
        started_ms,
        log: None,
        descendants: Vec::new(),
        output: String::new(),
        end: None,
        group_gone: false,
    }
}

/// Whether this is news to the record.
pub(super) fn note_group_gone(record: &mut Record) -> bool {
    !std::mem::replace(&mut record.group_gone, true)
}

/// Fills in how it ended; a first ending without an exit status gets one later.
pub(super) fn set_end(record: &mut Record, exit: Option<&Exit>, by_connection: bool) -> bool {
    let (code, signal) = match exit {
        Some(Exit::Code(code)) => (Some(*code), None),
        Some(Exit::Signal(signal)) => (None, Some(*signal)),
        Some(Exit::TimedOut) | None => (None, None),
    };
    match &mut record.end {
        None => {
            record.end = Some(End {
                ended_ms: now_ms(),
                code,
                signal,
                by_connection,
            });
        }
        Some(end) if end.code.is_none() && end.signal.is_none() => {
            end.code = code;
            end.signal = signal;
        }
        Some(_) => {}
    }
    true
}

/// When `pid` started, to tell it apart from a later process with the same pid.
pub(super) fn start_of(pid: u32) -> Option<u64> {
    ProcessIdentity::of(pid)
        .ok()
        .flatten()
        .map(|identity| identity.start_time_us)
}

pub(super) fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| {
            u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
        })
}
