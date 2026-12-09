//! Worktrees of an account's projects, as a phone sees and handles them: a new conversation may
//! start in one, and a project lists its own. A worktree is an id the computer gave it, a name
//! and a branch; never a path.

use cm_chat_proto::{InstanceId, Timestamp};
use serde::{Deserialize, Serialize};

use crate::api::lenient::or_unknown;

/// The worktree a new conversation starts in (`chat.start`, `list.start`), sent only to a
/// computer that gave `worktreeStart`. A name of one the project has already opens it; any
/// other name, or none, makes a new one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewWorktree {
    /// Left out, Claude Code names a new one. Starts with a letter or a digit, then those and
    /// `.`, `_`, `-`; at most 64.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// What a new one starts from; Claude Code's own default when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<WorktreeBase>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeBase {
    /// The default branch as the remote last had it.
    Fresh,
    /// Where the project's folder stands now.
    Head,
    #[default]
    #[serde(other)]
    Unknown,
}

/// `worktree.list`: a project's worktrees, the newest first. Needs view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ListWorktrees {
    pub account: InstanceId,
    /// A [`ListProject::id`](crate::api::ListProject::id).
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeList {
    /// At most [`MAX_WORKTREES`](crate::api::limits::MAX_WORKTREES).
    #[serde(default)]
    pub worktrees: Vec<WorktreeEntry>,
    /// The project has more than the list holds.
    #[serde(default)]
    pub is_partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeEntry {
    /// 1–64 of `[A-Za-z0-9_-]`, the computer's own name for it in this account.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Conversations that ran in it, as the account's list names them.
    #[serde(default)]
    pub conversations: u32,
    /// A conversation runs in it now.
    #[serde(default)]
    pub is_in_use: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<Timestamp>,
}

/// `worktree.status`: how one worktree stands now, as the computer's app shows it under a
/// conversation's branch. Needs view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorktreeStatusQuery {
    pub account: InstanceId,
    /// A [`WorktreeEntry::id`], or the `worktree` id a conversation's row names.
    pub worktree: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorktreeStatus {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// Files changed and not committed, and their lines.
    #[serde(default)]
    pub changed_files: u32,
    #[serde(default)]
    pub added: u32,
    #[serde(default)]
    pub removed: u32,
    /// Commits of its branch the branch it came from lacks.
    #[serde(default)]
    pub ahead: u32,
    #[serde(default, deserialize_with = "or_unknown")]
    pub merge: WorktreeMerge,
    #[serde(default)]
    pub is_in_use: bool,
}

/// Whether removing it loses work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WorktreeMerge {
    /// Everything of it is in the branch it came from.
    Merged,
    /// It holds commits or changes nowhere else.
    Unmerged,
    #[default]
    #[serde(other)]
    Unknown,
}

/// `worktree.remove`: removes a worktree and its branch, as the computer's app does once the
/// person confirmed. One a conversation runs in is refused with `chatOpen`. Needs full access.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveWorktree {
    pub account: InstanceId,
    pub worktree: String,
    pub key: String,
    /// The person confirmed. Without it the request is refused with `invalid{confirm}`.
    pub confirm: bool,
    /// The person confirmed a second time that what is in it and nowhere else goes too.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unmerged: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(
    tag = "outcome",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum WorktreeRemoval {
    Removed,
    /// Not removed: it holds work nowhere else, and `unmerged` was not set. Ask the person
    /// again, saying how much.
    Unmerged {
        #[serde(default)]
        ahead: u32,
        #[serde(default)]
        changed_files: u32,
    },
    #[default]
    #[serde(other)]
    Unknown,
}
