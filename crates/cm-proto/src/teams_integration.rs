//! Merging a goal's work. See `docs/crew.md`〈git〉.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Most conflicting files an answer lists.
pub const MAX_CONFLICT_FILES: usize = 50;
/// Longest file name kept in such a list, in characters.
pub const MAX_CONFLICT_FILE_CHARS: usize = 400;

/// How a goal of before the crew landed, as the store keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TeamLanding {
    /// The branch it went into.
    pub into: String,
    /// The integration branch's commit that landed.
    pub commit: String,
    /// The work branch only moved forward; else a merge commit was made.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_fast_forward: bool,
    pub at: Timestamp,
    /// Who landed it. Absent before 2026-11-30, when only the person could.
    #[serde(default, skip_serializing_if = "crate::TeamActor::is_user")]
    pub by: crate::TeamActor,
}
