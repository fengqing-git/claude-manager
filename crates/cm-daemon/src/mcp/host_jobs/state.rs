//! What a record says became of its command, as it stands now.

use std::io::Read;
use std::path::Path;
use std::time::UNIX_EPOCH;

use cm_model::InstanceId;
use cm_proto::MAX_CREW_JOB_COMMAND_CHARS;
use jiff::Timestamp;

use super::alive::{Alive, is_same};
use super::record::{Marker, Record, RecordKind, has_marker};
use super::tail;
use super::types::{EndCause, HostJob, HostJobKey, HostJobKind, HostJobState, JobOwner};

/// What surrounds a record.
pub(super) struct Around<'a> {
    pub(super) instance: Option<InstanceId>,
    pub(super) connection: &'a str,
    /// The connection's jobs folder, `<state>/jobs/<connection>`.
    pub(super) folder: &'a Path,
    /// Whether cm-hostctl still runs it.
    pub(super) is_open: bool,
    pub(super) owner: Option<&'a JobOwner>,
    /// Records of shells that ended before this are not matched by their group alone.
    pub(super) daemon_started_ms: u64,
}

struct Ending {
    state: HostJobState,
    ended_ms: Option<u64>,
    exit_code: Option<i32>,
    signal: Option<i32>,
    cause: Option<EndCause>,
}

const RUNNING: Ending = Ending {
    state: HostJobState::Running,
    ended_ms: None,
    exit_code: None,
    signal: None,
    cause: None,
};

pub(super) fn describe(around: &Around<'_>, name: &str, record: &Record) -> HostJob {
    let was_stopped = has_marker(around.folder, name, Marker::Stopped);
    let ending = ending(record, around.is_open, was_stopped);
    let is_lingering = ending.state != HostJobState::Running
        && !Alive::of(
            record.pid,
            record.start_us,
            &record.descendants,
            record.owns_group(around.daemon_started_ms),
        )
        .is_empty();
    HostJob {
        key: HostJobKey {
            connection: around.connection.to_owned(),
            name: name.to_owned(),
        },
        instance: around.instance,
        owner: around.owner.cloned(),
        kind: match record.kind {
            RecordKind::Job => HostJobKind::Job,
            RecordKind::Detached => HostJobKind::Detached,
            RecordKind::Run => HostJobKind::Run,
        },
        id: record.id.chars().take(32).collect(),
        command: record
            .command
            .chars()
            .take(MAX_CREW_JOB_COMMAND_CHARS)
            .collect(),
        started_at: timestamp(record.started_ms),
        state: ending.state,
        ended_at: ending.ended_ms.map(timestamp),
        exit_code: ending.exit_code,
        signal: ending.signal,
        cause: ending.cause,
        is_lingering,
        tail: tail_of(around.folder, record),
        pid: record.pid,
        log: record.log.clone(),
    }
}

fn ending(record: &Record, is_open: bool, was_stopped: bool) -> Ending {
    let stopped = was_stopped.then_some(EndCause::Stopped);
    if record.kind == RecordKind::Detached {
        if is_same(record.pid, record.start_us) {
            return RUNNING;
        }
        return match detached_exit(record) {
            Some((code, ended_ms)) => Ending {
                state: HostJobState::Exited,
                ended_ms,
                exit_code: Some(code),
                signal: None,
                cause: stopped,
            },
            None => unknown_end(stopped),
        };
    }
    match record.end {
        Some(end) => Ending {
            state: HostJobState::Exited,
            ended_ms: Some(end.ended_ms),
            exit_code: end.code,
            signal: end.signal,
            cause: stopped.or(end.by_connection.then_some(EndCause::ConnectionEnded)),
        },
        None if is_open || is_same(record.pid, record.start_us) => RUNNING,
        None => unknown_end(stopped),
    }
}

/// Ended without saying how: known to have been stopped, or lost.
fn unknown_end(cause: Option<EndCause>) -> Ending {
    Ending {
        state: if cause.is_some() {
            HostJobState::Exited
        } else {
            HostJobState::Lost
        },
        cause,
        ..RUNNING
    }
}

/// The exit code a detached command's shell wrote beside its log, and when.
fn detached_exit(record: &Record) -> Option<(i32, Option<u64>)> {
    let path = record.log.as_ref()?.with_extension("exit");
    let file = cm_platform::open_without_links(&path).ok()?;
    let written = file
        .metadata()
        .ok()
        .and_then(|metadata| metadata.modified().ok())
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .and_then(|since| u64::try_from(since.as_millis()).ok());
    let mut text = String::new();
    file.take(32).read_to_string(&mut text).ok()?;
    Some((text.trim().parse().ok()?, written))
}

fn tail_of(folder: &Path, record: &Record) -> String {
    let Some(log) = &record.log else {
        return tail::last_lines(&record.output);
    };
    // Only a log in the account's own folder, as cm-hostctl writes them, or the daemon's.
    let logs = folder
        .parent()
        .and_then(Path::parent)
        .map(|state| state.join("logs"));
    if log.parent().map(Path::to_owned) == logs {
        tail::of_log(log)
    } else {
        String::new()
    }
}

pub(super) fn timestamp(millis: u64) -> Timestamp {
    i64::try_from(millis)
        .ok()
        .and_then(|millis| Timestamp::from_millisecond(millis).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}
