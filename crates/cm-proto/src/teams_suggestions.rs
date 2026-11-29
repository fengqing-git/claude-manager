//! Suggestion cards (建議卡): what Claude Manager asks the person when no member can take a
//! task (fallback step 5, `docs/team-dispatch.md`〈建議卡〉). One click applies the action; the
//! tasks waiting on it are routed again.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::teams::{TeamMemberName, TeamRolePreset};
use crate::teams_dispatch::WorkKind;

/// Most tasks one suggestion lists.
pub const MAX_SUGGESTION_JOBS: usize = 100;
/// Most suggestions a team keeps; decided ones go first.
pub const MAX_TEAM_SUGGESTIONS: usize = 200;

/// Whether `id` is a suggestion id: `s` and five lowercase letters or digits.
pub fn is_suggestion_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    bytes.len() == 6
        && bytes[0] == b's'
        && bytes[1..]
            .iter()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit())
}

/// What applying a suggestion does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum TeamSuggestionAction {
    /// 「要不要把 Codex 加進『演算法』角色？」: adds `worker` last to `role`, concurrency 1.
    AddMember {
        role: String,
        worker: TeamMemberName,
    },
    /// The team has no role for the kind: adds the preset role, with `worker` when one is known.
    AddRole {
        preset: TeamRolePreset,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        worker: Option<TeamMemberName>,
    },
    /// Lets `role` (which has members) cover `kind` too.
    AddKind { role: String, kind: WorkKind },
    /// Turns borrowing on (團隊檔案 › 調度).
    AllowBorrowing,
    /// Nobody on this computer can do it: the card opens 陣容 at `role` to add someone.
    OpenLineup {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", ts(optional))]
        role: Option<String>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamSuggestionState {
    Open,
    Applied,
    Dismissed,
    /// Its tasks were placed some other way (a member added by hand, routed again, cancelled).
    Obsolete,
}

/// One suggestion card (`teams.suggestions`, the `teams.suggestion` event). The 監工
/// conversation of `goal` shows it at `created_at`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamSuggestion {
    /// See [`is_suggestion_id`].
    pub id: String,
    pub team: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub goal: Option<String>,
    /// The kind nobody could take.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub kind: Option<WorkKind>,
    /// The tasks waiting on it, at most [`MAX_SUGGESTION_JOBS`].
    pub jobs: Vec<String>,
    pub action: TeamSuggestionAction,
    pub state: TeamSuggestionState,
    pub created_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub decided_at: Option<Timestamp>,
}

/// Parameters of `teams.actOnSuggestion`: apply it, or dismiss it (its tasks keep waiting for
/// a member). Only an `open` one; `conflict` otherwise.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ActOnTeamSuggestion {
    pub suggestion: String,
    pub apply: bool,
}
