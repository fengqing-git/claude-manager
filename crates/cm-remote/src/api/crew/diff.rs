//! What one task changed, file by file (`crew.taskDiff`): the list of files, then one file's
//! hunks a page at a time. A file is named back by the id the list gave it, never by its path.

use serde::{Deserialize, Serialize};

use super::words::words;
use crate::api::lenient::or_unknown;

words! {
    CrewDiffStatus { Added, Modified, Deleted, Renamed, Copied, TypeChanged, }
}

/// `crew.taskDiff`: without `file`, the files it changed; with one, that file's hunks as well,
/// from `after` on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CrewTaskDiffQuery {
    pub task: String,
    /// A [`CrewDiffFile::id`] of the list.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// The `next` of the page before.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

/// One page, at most [`CREW_PAGE_BYTES`](crate::api::limits::CREW_PAGE_BYTES).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewTaskDiff {
    pub task: String,
    /// On a page without `after`: the files it changed, at most
    /// [`MAX_CREW_DIFF_FILES`](crate::api::limits::MAX_CREW_DIFF_FILES).
    #[serde(default)]
    pub files: Vec<CrewDiffFile>,
    /// The file whose hunks these are.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
    /// Added to those of the pages before; at most
    /// [`MAX_CREW_DIFF_LINES`](crate::api::limits::MAX_CREW_DIFF_LINES) lines in all.
    #[serde(default)]
    pub hunks: Vec<CrewDiffHunk>,
    /// `file` is binary: it has no hunks.
    #[serde(default)]
    pub is_binary: bool,
    /// Files, lines or characters past the limits are left out.
    #[serde(default)]
    pub is_cut: bool,
    /// The commits compared.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDiffFile {
    /// The computer's name for it in this list: 1–64 of `[A-Za-z0-9_-]`.
    pub id: String,
    /// Relative to the repository.
    #[serde(default)]
    pub path: String,
    /// `renamed` and `copied`: where from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    #[serde(default, deserialize_with = "or_unknown")]
    pub status: CrewDiffStatus,
    /// Absent for a binary file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub added: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<u32>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_binary: bool,
}

/// One hunk, as `git diff` numbers it; every line starts with ` `, `+`, `-` or `\`, each at
/// most [`MAX_CREW_DIFF_LINE_CHARS`](crate::api::limits::MAX_CREW_DIFF_LINE_CHARS).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CrewDiffHunk {
    #[serde(default)]
    pub old_start: u32,
    #[serde(default)]
    pub old_lines: u32,
    #[serde(default)]
    pub new_start: u32,
    #[serde(default)]
    pub new_lines: u32,
    #[serde(default)]
    pub lines: Vec<String>,
}
