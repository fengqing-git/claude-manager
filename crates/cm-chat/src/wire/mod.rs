//! The wire between the daemon and a conversation's bridge in Linux
//! (`guest/claude-gui/bridge.py`): JSON lines, read as the desktop's `protocol.ts` read them.
//! Nothing received ever runs; it is only checked, bounded and passed on as data.

mod announcements;
mod command;
mod detail;
mod event;
mod event_parse;
mod history;
mod lines;
mod mcp;
mod message;
mod mode;
mod suggestion;
pub(crate) mod values;
mod worktree;

pub use command::{BridgeCommand, CopyMode, Decision, EncodeError, FillMode, View, encode_source};
pub use detail::{ImageMediaType, PatchHunk, SourceLink, ToolDetail};
pub use event::{
    AttentionReason, BridgeEvent, ChatUsage, ContextCategory, EffortWord, FillRefusal,
    InFlightTask, LaunchedTask, PlanItem, PlanStatus, RateLimit, SettledOutcome, SlashCommand,
    TurnUsage, WorktreeRef,
};
pub use history::{AgentRun, HistoryItem, HistoryMessage, SessionSummary, TaskEnded};
pub use lines::LineSplitter;
pub use mcp::{McpServerState, McpSource, McpStatus};
pub use message::{
    AppRequestKind, BridgeMessage, CancelReason, FileEntry, Hello, MAX_PLUGIN_DIRS,
    MarketplaceState, PermissionRequest, PluginTier, Ready, RequestKind, WorktreeBase,
};
pub use suggestion::{Destination, PermissionRule, PermissionSuggestion, RuleBehavior};
pub use worktree::{
    RemoveReason, RepoInfo, RepoState, SessionWorktree, WorktreeMessage, WorktreeRow,
};

/// Why a line from the bridge was not taken.
#[derive(Debug, thiserror::Error)]
pub enum LineRejected {
    #[error("the line is not JSON")]
    NotJson(#[source] serde_json::Error),
    #[error("the line is not a JSON object")]
    NotObject,
    /// No message this side knows, or one not of its shape.
    #[error("the line is no message this side knows")]
    Unrecognised,
}

/// One line from the bridge, newline left out.
pub fn parse_line(line: &str) -> Result<BridgeMessage, LineRejected> {
    let raw: serde_json::Value = serde_json::from_str(line).map_err(LineRejected::NotJson)?;
    let raw = raw.as_object().ok_or(LineRejected::NotObject)?;
    message::parse_message(raw).ok_or(LineRejected::Unrecognised)
}
