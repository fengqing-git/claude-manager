//! How a runner's conversation begins: whether `claude` starts a new conversation or takes one
//! up, what it was asked to start with, and what a restart left waiting.

use std::time::Duration;

use cm_proto::TtySize;
use cm_proto::chat::{ChatImage, PermissionModeId};
use serde::{Deserialize, Serialize};

use crate::chat::recovery::{Breakage, RecoveryPolicy};

/// How `claude` starts, by Claude Code's session id in lower case.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum LaunchStart {
    /// A new conversation under an id the daemon made (`--session-id`); the bridge is asked
    /// whether the CLI wrote it already (`claim`), and then it is taken up instead.
    New { session: String },
    /// Writes on in a saved conversation (`--resume`).
    Resume { session: String },
    /// A new conversation from a saved one's past (`--resume --fork-session`). Its own id is
    /// known once its plugin says `hello`; until then it answers to `session`'s.
    Fork { session: String },
}

impl LaunchStart {
    pub(crate) fn session(&self) -> &str {
        match self {
            Self::New { session } | Self::Resume { session } | Self::Fork { session } => session,
        }
    }

    /// The id a new conversation was to start under, for `init`'s `claim`.
    pub(crate) fn claim(&self) -> Option<&str> {
        match self {
            Self::New { session } => Some(session),
            _ => None,
        }
    }

    pub(crate) fn is_resumed(&self) -> bool {
        !matches!(self, Self::New { .. })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum WorktreeBase {
    #[default]
    Fresh,
    Head,
}

/// `WorktreeLaunch` of `worktreeModel.ts`: a worktree `claude --worktree` starts in.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WorktreeLaunch {
    /// None lets the CLI pick one.
    pub(crate) name: Option<String>,
    pub(crate) base: WorktreeBase,
    /// Pass `worktree.baseRef`: the person chose a base other than the session's own.
    pub(crate) sets_base: bool,
    /// The name was a listed worktree's.
    pub(crate) is_existing: bool,
}

/// What the person chose to start `claude` with; none of it leaves the CLI's own choice.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LaunchChoice {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mode: Option<PermissionModeId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) effort: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) worktree: Option<WorktreeLaunch>,
}

/// An image of a waiting message, kept in the host's `images/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedImage {
    pub(crate) image: ChatImage,
    /// The host's own id for the file.
    pub(crate) stored: String,
}

/// A message that waits to be sent, whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SavedMessage {
    pub(crate) key: String,
    pub(crate) text: String,
    #[serde(default)]
    pub(crate) images: Vec<SavedImage>,
}

/// A conversation started again after something ended under it (stage2.md, 執行者當掉後的重建).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rebuild {
    pub(crate) cause: Breakage,
    /// How long its bridge waits before it opens.
    pub(crate) delay: Duration,
    /// A fork its plugin has not named, or that said nothing yet, goes on under the name its
    /// viewers know until its plugin names it.
    pub(crate) stand_in: Option<String>,
    /// It broke too often: nothing is opened, and the conversation ends at once.
    pub(crate) is_given_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunnerConfig {
    pub(crate) start: LaunchStart,
    pub(crate) launch: LaunchChoice,
    pub(crate) title: String,
    /// The terminal's size to start `claude` at; else the host's last, else 120×40.
    pub(crate) size: Option<TtySize>,
    /// The session of the conversation that started this one.
    pub(crate) parent: Option<String>,
    /// Claude opened it itself: it counts toward the account's task limit while it runs.
    pub(crate) is_sub_session: bool,
    /// Messages to send once `claude` can take them, oldest first: a restart's queue.
    pub(crate) queue: Vec<SavedMessage>,
    pub(crate) is_unseen: bool,
    /// The sessions the host ran before this one, oldest first.
    pub(crate) chain: Vec<String>,
    /// How what ends under the conversation is rebuilt.
    pub(crate) recovery: RecoveryPolicy,
    pub(crate) rebuild: Option<Rebuild>,
    /// A team's 監工 main conversation (`crate::lead`): what its `claude` gets besides the
    /// account's own. Kept in memory only, never in `conversation.json`.
    pub(crate) lead: Option<LeadLaunch>,
}

/// What a 監工 main conversation's `claude` starts with: the lead's `team` server and its
/// instructions (`docs/role-teams.md`〈監工主對話〉).
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct LeadLaunch {
    /// `builtin:team/lead/<team>`: the team's tools, open only to this run's own session.
    pub(crate) server: String,
    /// What `--append-system-prompt` adds: the team, its roles, its memory and the rules.
    pub(crate) instructions: String,
    /// Its `claude` is stuck when its plugin has not said `hello` this long after its terminal
    /// opened (`runner::lead_start`).
    pub(crate) ready_within: std::time::Duration,
}

impl std::fmt::Debug for LeadLaunch {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("LeadLaunch")
            .field("instructions_bytes", &self.instructions.len())
            .field("ready_within", &self.ready_within)
            .finish_non_exhaustive()
    }
}

impl RunnerConfig {
    pub(crate) fn new(start: LaunchStart, launch: LaunchChoice) -> Self {
        Self {
            start,
            launch,
            title: String::new(),
            size: None,
            parent: None,
            is_sub_session: false,
            queue: Vec::new(),
            is_unseen: false,
            chain: Vec::new(),
            recovery: RecoveryPolicy::default(),
            rebuild: None,
            lead: None,
        }
    }
}
