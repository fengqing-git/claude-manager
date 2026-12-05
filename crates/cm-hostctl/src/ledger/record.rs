//! What is written about each command. cm-daemon reads these files (`mcp/host_jobs`) for its
//! jobs panel and to make sure nothing is left running; `fixture.json` is what both are held to.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Longest command kept.
pub(crate) const MAX_COMMAND_CHARS: usize = 4_000;
/// Most recent output kept of a job.
pub(crate) const OUTPUT_BYTES: usize = 8 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum Kind {
    /// A `run` call, recorded only so that nothing of it is left behind.
    Run,
    /// A `job_start` job that ends with the connection.
    Job,
    /// A `job_start` job that outlives it.
    Detached,
}

/// A process told apart from a later one with the same pid.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ProcessMark {
    pub(crate) pid: u32,
    /// Microseconds since the Unix epoch.
    pub(crate) start_us: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Record {
    pub(crate) kind: Kind,
    /// The id Claude knows it by (`j1`, `d1234`); empty for `run`.
    pub(crate) id: String,
    /// The shell, which leads its own process group on Unix.
    pub(crate) pid: u32,
    pub(crate) start_us: Option<u64>,
    /// Empty for `run`.
    pub(crate) command: String,
    pub(crate) cwd: String,
    /// Unix milliseconds.
    pub(crate) started_ms: u64,
    /// A detached job's output; its exit code goes to the same path ending in `.exit`.
    pub(crate) log: Option<PathBuf>,
    pub(crate) descendants: Vec<ProcessMark>,
    /// The end of a job's output.
    pub(crate) output: String,
    pub(crate) end: Option<End>,
    /// The command ended and its group was seen empty: its number may be another's now.
    pub(crate) group_gone: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct End {
    /// Unix milliseconds.
    pub(crate) ended_ms: u64,
    pub(crate) code: Option<i32>,
    pub(crate) signal: Option<i32>,
    /// The connection ended and took it along.
    pub(crate) by_connection: bool,
}

#[cfg(test)]
pub(crate) fn sample() -> Record {
    Record {
        kind: Kind::Job,
        id: "j1".to_owned(),
        pid: 4242,
        start_us: Some(1_765_000_000_000_000),
        command: "cargo test".to_owned(),
        cwd: "/Users/someone/project".to_owned(),
        started_ms: 1_765_000_000_000,
        log: None,
        descendants: vec![ProcessMark {
            pid: 4243,
            start_us: 1_765_000_000_100_000,
        }],
        output: "test result: ok\n".to_owned(),
        end: Some(End {
            ended_ms: 1_765_000_060_000,
            code: Some(0),
            signal: None,
            by_connection: false,
        }),
        group_gone: true,
    }
}
