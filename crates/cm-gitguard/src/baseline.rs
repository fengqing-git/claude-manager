//! What the user's own version of each guarded file looked like: the state the guard
//! returns to when an account changes it.

use serde::{Deserialize, Serialize};

use crate::bytes::Bytes;
use crate::config::edit::Approved;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub(crate) enum Baseline {
    /// A configuration file and the dangerous entries it may keep.
    #[serde(rename_all = "camelCase")]
    Config {
        approved: Vec<Approved>,
        sha256: String,
        mode: u32,
        copy: Option<String>,
    },
    /// A configuration file git refuses to read, so nothing in it counts as approved.
    #[serde(rename_all = "camelCase")]
    BrokenConfig {
        sha256: String,
        mode: u32,
        copy: Option<String>,
    },
    /// The hooks in a hooks folder.
    Hooks { hooks: Vec<Hook> },
    /// A `.git` file, a `commondir` file, or a symbolic link, and where it points.
    #[serde(rename_all = "camelCase")]
    Link {
        is_symlink: bool,
        target: Bytes,
        mode: u32,
    },
    /// Nothing git would use is there.
    Absent,
}

/// An entry of a hooks folder that git could run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Hook {
    pub(crate) name: Bytes,
    pub(crate) is_symlink: bool,
    pub(crate) mode: u32,
    /// Of the contents, or of the link target.
    pub(crate) sha256: String,
    /// A kept copy of a file's contents (a link's target is `target`).
    pub(crate) copy: Option<String>,
    pub(crate) target: Option<Bytes>,
}

impl Hook {
    /// Whether git would see the same thing: same kind, contents, and executable bit.
    pub(crate) fn is_same(&self, other: &Self) -> bool {
        self.is_symlink == other.is_symlink
            && self.sha256 == other.sha256
            && (self.mode & 0o111 != 0) == (other.mode & 0o111 != 0)
    }
}

impl Baseline {
    /// Ids of the kept copies this baseline refers to.
    pub(crate) fn copies(&self) -> Vec<&str> {
        match self {
            Self::Config { copy, .. } | Self::BrokenConfig { copy, .. } => {
                copy.iter().map(String::as_str).collect()
            }
            Self::Hooks { hooks } => hooks
                .iter()
                .filter_map(|hook| hook.copy.as_deref())
                .collect(),
            Self::Link { .. } | Self::Absent => Vec::new(),
        }
    }
}
