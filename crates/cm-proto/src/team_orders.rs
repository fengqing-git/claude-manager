//! Who works on tasks, and what holds them back. See `docs/crew.md`.

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

/// A kind of worker a task may go to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamWorkerKind {
    /// A Claude Manager account (Claude Code in its Linux).
    Account,
    Codex,
    ClaudeCode,
    Gemini,
    Antigravity,
    Custom,
    /// Any agent CLI from the catalog (`HostAgentKind::Cli`).
    Cli,
}

/// Why an account has no room for one more session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TeamRestReason {
    /// Its conversations hold so many MCP connections that one more Claude Code session might
    /// not get its tools.
    ConnectionsFull,
    /// Its Linux has too little memory available for one more Claude Code session.
    MemoryLow,
}

/// Parameters of `crew.endRest`: the account or the agent on this computer, never both.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EndTeamRest {
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub helper: Option<InstanceId>,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub agent: Option<String>,
}
