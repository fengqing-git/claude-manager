//! What the daemon knows about the commands accounts run on this computer. Commands and
//! output may hold secrets, so nothing here prints them.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Shared build slots of this computer (cm-hostctl's `build_slots::SLOTS`).
pub(crate) const BUILD_SLOTS: u32 = 2;

/// The crew conversation a command belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum JobOwner {
    Lead { goal: String },
    Member { task: String },
}

/// One command, the same across daemon restarts; written `<connection>.<name>`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) struct HostJobKey {
    /// The daemon's id of the `host` connection that ran it.
    pub(super) connection: String,
    /// cm-hostctl's name of its record: `j1`, `d1234` or `r2`.
    pub(super) name: String,
}

#[derive(Debug, thiserror::Error)]
#[error("this is not a job id")]
pub(crate) struct NotAJobId;

impl fmt::Display for HostJobKey {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.connection, self.name)
    }
}

impl FromStr for HostJobKey {
    type Err = NotAJobId;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (connection, name) = text.split_once('.').ok_or(NotAJobId)?;
        if !is_connection_id(connection) || !is_record_name(name) {
            return Err(NotAJobId);
        }
        Ok(Self {
            connection: connection.to_owned(),
            name: name.to_owned(),
        })
    }
}

pub(super) fn is_connection_id(text: &str) -> bool {
    text.len() == 36 && uuid::Uuid::try_parse(text).is_ok()
}

pub(super) fn is_record_name(name: &str) -> bool {
    name.strip_prefix(['j', 'd', 'r']).is_some_and(|number| {
        (1..=10).contains(&number.len()) && number.bytes().all(|byte| byte.is_ascii_digit())
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostJobKind {
    /// A `job_start` job that ends with its session.
    Job,
    /// A `job_start` job that outlives its session.
    Detached,
    /// A `run` call that left something running.
    Run,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HostJobState {
    Running,
    Exited,
    /// Its host program went away before it said how the command ended.
    Lost,
}

/// Why a command that did not end by itself ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EndCause {
    /// Stopped through the daemon.
    Stopped,
    ConnectionEnded,
}

#[derive(Clone)]
pub(crate) struct HostJob {
    pub(crate) key: HostJobKey,
    /// The account whose `host` connection ran it; `None` for one the daemon started itself.
    pub(crate) instance: Option<InstanceId>,
    /// `None` for a session that is not a crew's.
    pub(crate) owner: Option<JobOwner>,
    pub(crate) kind: HostJobKind,
    /// The id the session knows it by (`j1`, `d1234`); empty for `run`.
    pub(crate) id: String,
    /// Never log it. Empty for `run`.
    pub(crate) command: String,
    pub(crate) started_at: Timestamp,
    pub(crate) state: HostJobState,
    pub(crate) ended_at: Option<Timestamp>,
    pub(crate) exit_code: Option<i32>,
    /// The Unix signal that ended it, when no exit code is known.
    pub(crate) signal: Option<i32>,
    pub(crate) cause: Option<EndCause>,
    /// Ended, but something it started still runs; stopping it ends that.
    pub(crate) is_lingering: bool,
    /// Its last lines; never log them.
    pub(crate) tail: String,
    /// The shell that runs the command.
    pub(crate) pid: u32,
    /// A detached command's output file.
    pub(crate) log: Option<PathBuf>,
}

impl HostJob {
    /// Whether any of it runs: its command, or what that left running.
    pub(crate) fn is_active(&self) -> bool {
        self.state == HostJobState::Running || self.is_lingering
    }
}

impl fmt::Debug for HostJob {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("HostJob")
            .field("key", &self.key)
            .field("instance", &self.instance)
            .field("owner", &self.owner)
            .field("kind", &self.kind)
            .field("state", &self.state)
            .field("exit_code", &self.exit_code)
            .field("signal", &self.signal)
            .field("cause", &self.cause)
            .field("is_lingering", &self.is_lingering)
            .finish_non_exhaustive()
    }
}

/// Who holds or waits for a build slot.
#[derive(Clone)]
pub(crate) struct BuildEntry {
    /// The account's name.
    pub(crate) account: String,
    pub(crate) instance: Option<InstanceId>,
    pub(crate) owner: Option<JobOwner>,
    /// The first build step, shortened and masked.
    pub(crate) command: String,
    pub(crate) since: Option<Timestamp>,
}

/// The build slots every account shares; local agents and the user do not queue here.
#[derive(Clone, Default)]
pub(crate) struct BuildQueue {
    pub(crate) running: Vec<BuildEntry>,
    /// In the order they get a slot.
    pub(crate) queued: Vec<BuildEntry>,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum StopJobError {
    #[error("there is no such job")]
    NotFound,
    #[error("the job and what it started have already ended")]
    NotRunning,
    #[error("part of the job is still running")]
    StillRunning,
    #[error("the job could not be stopped")]
    Io(#[from] std::io::Error),
}
