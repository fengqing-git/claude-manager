//! What a record says became of its command, as it stands now.

use std::io::Read;
use std::path::Path;

use cm_model::InstanceId;
use cm_proto::MAX_CREW_JOB_COMMAND_CHARS;
use jiff::Timestamp;

use super::alive::{Alive, is_same};
use super::record::{Marker, Record, RecordKind, marked_ms, written_ms};
use super::tail;
use super::types::{EndCause, HostJob, HostJobKey, HostJobKind, HostJobState, JobOwner};

/// A command that leaves within this of being stopped does so because of it. One that could not be
/// stopped, as another user's cannot, goes on, and ends in its own way.
const HEEDS_WITHIN_MS: u64 = 30_000;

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
    let stopped_ms = marked_ms(around.folder, name, Marker::Stopped);
    let ending = ending(record, around.is_open, stopped_ms);
    let is_own = around.instance.is_none();
    let is_lingering = ending.state != HostJobState::Running
        && !Alive::of_record(record, is_own, around.daemon_started_ms).is_empty();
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

fn ending(record: &Record, is_open: bool, stopped_ms: Option<u64>) -> Ending {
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
                cause: stopped(stopped_ms, ended_ms, true),
            },
            None => unknown_end(stopped(stopped_ms, None, false)),
        };
    }
    match record.end {
        Some(end) => {
            // A `run` is listed only for what it left running: how the call itself ended says
            // nothing of that.
            let ended_ms = (record.kind != RecordKind::Run).then_some(end.ended_ms);
            Ending {
                state: HostJobState::Exited,
                ended_ms: Some(end.ended_ms),
                exit_code: end.code,
                signal: end.signal,
                cause: stopped(stopped_ms, ended_ms, end.code.is_some())
                    .or(end.by_connection.then_some(EndCause::ConnectionEnded)),
            }
        }
        None if is_open || is_same(record.pid, record.start_us) => RUNNING,
        None => unknown_end(stopped(stopped_ms, None, false)),
    }
}

/// Whether being stopped at `stopped_ms` ended a command. Of one that had ended by then only what
/// it left running was stopped (cm-hostctl's `Ledger::is_stopped` says the same), and one that
/// left with a code of its own (`has_code`) long after did not heed it.
fn stopped(stopped_ms: Option<u64>, ended_ms: Option<u64>, has_code: bool) -> Option<EndCause> {
    let stopped_ms = stopped_ms?;
    let is_heeded = ended_ms.is_none_or(|ended_ms| {
        ended_ms
            .checked_sub(stopped_ms)
            .is_some_and(|went_on| !has_code || went_on <= HEEDS_WITHIN_MS)
    });
    is_heeded.then_some(EndCause::Stopped)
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
        .and_then(|metadata| written_ms(&metadata));
    let mut text = String::new();
    file.take(32).read_to_string(&mut text).ok()?;
    Some((text.trim().parse().ok()?, written))
}

fn tail_of(folder: &Path, record: &Record) -> String {
    if record.log.is_none() {
        return tail::last_lines(&record.output);
    }
    record.own_log(folder).map(tail::of_log).unwrap_or_default()
}

pub(super) fn timestamp(millis: u64) -> Timestamp {
    i64::try_from(millis)
        .ok()
        .and_then(|millis| Timestamp::from_millisecond(millis).ok())
        .unwrap_or(Timestamp::UNIX_EPOCH)
}
