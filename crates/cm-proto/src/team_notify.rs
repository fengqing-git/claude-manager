//! The tools of a task's run on this computer.

use serde::{Deserialize, Serialize};

/// Parameters of the `team.taskTools` stream: the tools a task's agent on this computer uses (an
/// MCP connection, as bytes), for the run's token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamTaskTools {
    pub job: String,
    pub token: String,
}

/// Result of `team.taskTools`; the MCP connection's bytes follow as DATA frames.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TeamTaskToolsOpened {}
