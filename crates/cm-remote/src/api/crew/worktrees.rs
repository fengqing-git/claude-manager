//! 協作's worktrees on the computer, and those tasks of before the rewrite left. A phone is told
//! each one's name and id only, never where it is; it removes one by id, and cleans the old ones
//! up once for the project, after it asked the person.

use cm_chat_proto::Timestamp;
use serde::{Deserialize, Serialize};

use super::words::words;
use crate::api::lenient::or_unknown;

words! {
    CrewWorktreeState {
        /// Its task is under way.
        Active,
        /// Its task is done and not merged yet.
        Done,
        /// Handed in and not confirmed.
        HandIn,
        /// Closed with its worktree kept.
        Kept,
        /// Merged: it may be removed.
        Merged,
        /// Made ahead for a task to come.
        Spare,
    }
}

/// `crew.worktrees`: in pages, at most
/// [`MAX_CREW_WORKTREES`](crate::api::limits::MAX_CREW_WORKTREES) in all.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewWorktreesQuery {
    pub project: String,
    /// The `next` of the page before; without it, the first page.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWorktrees {
    pub project: String,
    #[serde(default)]
    pub worktrees: Vec<CrewWorktree>,
    /// Sizes are still being measured: ask again shortly.
    #[serde(default)]
    pub is_measuring: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewWorktree {
    /// The computer's own name for it: 1–64 of `[A-Za-z0-9_-]`.
    pub id: String,
    /// Its folder's name.
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub goal: Option<String>,
    /// Its task's title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub state: CrewWorktreeState,
    /// Its work is on the goal's branch.
    #[serde(default)]
    pub is_merged: bool,
    /// Its size on disk, once measured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changed_at: Option<Timestamp>,
}

/// `crew.removeWorktree`: the person removes one. `confirm` says the phone asked; one whose work
/// is not merged needs `unmerged` too, after the phone asked again. The answer is the first page
/// of `crew.worktrees`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RemoveCrewWorktree {
    pub project: String,
    /// A [`CrewWorktree::id`].
    pub id: String,
    pub confirm: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unmerged: bool,
}

/// `crew.oldWorktrees`: what tasks of before the rewrite left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewOldWorktreesQuery {
    pub project: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewOldWorktrees {
    pub project: String,
    /// Oldest first, at most
    /// [`MAX_CREW_OLD_WORKTREES`](crate::api::limits::MAX_CREW_OLD_WORKTREES).
    #[serde(default)]
    pub tasks: Vec<CrewOldWorktree>,
    #[serde(default)]
    pub total: u32,
    /// The person agreed: they are cleaned up in the background, as far as they may be.
    #[serde(default)]
    pub is_agreed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewOldWorktree {
    pub task: String,
    #[serde(default)]
    pub title: String,
    /// Its folder's name.
    #[serde(default)]
    pub folder: String,
    /// Why it stayed when it was last tried, in plain words, without paths or addresses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kept: Option<String>,
}

/// `crew.cleanOldWorktrees`: the person agrees, for the project, after the phone showed the
/// list and asked (`confirm`). The answer is the list as it then stands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CleanCrewOldWorktrees {
    pub project: String,
    pub confirm: bool,
}
