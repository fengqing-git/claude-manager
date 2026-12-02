//! `manifest.json`, the first file of a `.cmpatch`: the complete new bundle, one entry per
//! folder, file and link, in path order. Files say where their bytes come from: the installed
//! bundle's file at the same path (`unchanged`), a zstd blob made against that file (`patch`),
//! or a blob of the whole file (`full`). Blobs are `blobs/<n>.zst`, numbered in entry order.
//! `removed` names the installed bundle's files and links the new one lacks: building a new
//! bundle beside the installed one has no use for it, updating the installed folder in place
//! (`inplace`) removes them.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::paths::{check_path, check_target, parent};

/// The format version (`v`).
pub const FORMAT: u32 = 1;
pub(crate) const MANIFEST_NAME: &str = "manifest.json";
/// Far above any bundle's manifest.
pub(crate) const MAX_MANIFEST: u64 = 32 << 20;
const MAX_ENTRIES: usize = 200_000;
/// Larger than any one file of the app.
pub(crate) const MAX_FILE: u64 = 4 << 30;
/// Permission bits only: no set-id or sticky bits.
const MAX_MODE: u32 = 0o777;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    pub v: u32,
    pub platform: String,
    pub from: String,
    pub to: String,
    pub entries: Vec<Entry>,
    /// In path order.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub path: String,
    pub kind: Kind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mode: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size: Option<u64>,
    /// Lowercase hex.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    /// A link's target, relative to the link's folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<Source>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    File,
    Dir,
    Symlink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Unchanged,
    Patch,
    Full,
}

/// Which update a patch makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    /// `macos-arm64` or `windows-x64`.
    pub platform: String,
    /// The installed version it applies to.
    pub from: String,
    /// The version it makes.
    pub to: String,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ManifestError {
    #[error("the manifest is not readable JSON of format {FORMAT}")]
    Unreadable,
    #[error("the manifest has format {0}, not {FORMAT}")]
    Format(u32),
    #[error("the manifest lists no entries or too many")]
    Count,
    #[error("the manifest's path {path:?} {reason}")]
    Path { path: String, reason: &'static str },
    #[error("the manifest lists {0:?} twice")]
    Duplicate(String),
    #[error("the manifest lists {0:?} out of order or before its folder")]
    Order(String),
    #[error("the manifest's entry {path:?} has a missing or unexpected {field}")]
    Field { path: String, field: &'static str },
    #[error("the link {path:?} {reason}")]
    Target { path: String, reason: &'static str },
    #[error("the manifest removes {0:?}, which it lists, twice or out of order")]
    Removed(String),
}

/// A checked manifest, ready to apply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    pub(crate) header: Header,
    pub(crate) items: Vec<Item>,
    pub(crate) removed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Item {
    Dir {
        path: String,
        mode: u32,
    },
    File {
        path: String,
        mode: u32,
        size: u64,
        sha256: [u8; 32],
        content: Content,
    },
    Symlink {
        path: String,
        target: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    Unchanged,
    /// The blob's name; decoded against the installed file at the same path.
    Patch(String),
    Full(String),
}

impl Item {
    pub(crate) fn path(&self) -> &str {
        match self {
            Self::Dir { path, .. } | Self::File { path, .. } | Self::Symlink { path, .. } => path,
        }
    }
}

/// The name of the `index`th blob.
pub(crate) fn blob_name(index: usize) -> String {
    format!("blobs/{index}.zst")
}

impl Manifest {
    pub(crate) fn parse(bytes: &[u8]) -> Result<Plan, ManifestError> {
        let manifest: Self =
            serde_json::from_slice(bytes).map_err(|_| ManifestError::Unreadable)?;
        manifest.check()
    }

    /// Every rule a patch must meet before anything is written.
    pub(crate) fn check(self) -> Result<Plan, ManifestError> {
        if self.v != FORMAT {
            return Err(ManifestError::Format(self.v));
        }
        if self.entries.is_empty() || self.entries.len() > MAX_ENTRIES {
            return Err(ManifestError::Count);
        }
        let mut kinds: HashMap<&str, Kind> = HashMap::new();
        let mut folded: HashSet<String> = HashSet::new();
        let mut previous: Option<&str> = None;
        let mut blobs = 0;
        let mut items = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let path = entry.path.as_str();
            check_path(path).map_err(|reason| ManifestError::Path {
                path: path.to_owned(),
                reason,
            })?;
            if !folded.insert(fold(path)) {
                return Err(ManifestError::Duplicate(path.to_owned()));
            }
            let is_ordered = previous.is_none_or(|previous| previous < path);
            let has_folder =
                parent(path).is_none_or(|folder| kinds.get(folder) == Some(&Kind::Dir));
            if !is_ordered || !has_folder {
                return Err(ManifestError::Order(path.to_owned()));
            }
            previous = Some(path);
            kinds.insert(path, entry.kind);
            items.push(item(entry, &mut blobs)?);
        }
        if self.removed.len() > MAX_ENTRIES {
            return Err(ManifestError::Count);
        }
        let mut previous: Option<&str> = None;
        for path in &self.removed {
            check_path(path).map_err(|reason| ManifestError::Path {
                path: path.clone(),
                reason,
            })?;
            let is_ordered = previous.is_none_or(|previous| previous < path.as_str());
            if !is_ordered || !folded.insert(fold(path)) {
                return Err(ManifestError::Removed(path.clone()));
            }
            previous = Some(path);
        }
        Ok(Plan {
            header: Header {
                platform: self.platform,
                from: self.from,
                to: self.to,
            },
            items,
            removed: self.removed,
        })
    }
}

/// A path as the file system compares it: APFS sees the composed and decomposed forms of a
/// name as one, and APFS and NTFS ignore case.
pub(crate) fn fold(path: &str) -> String {
    icu_normalizer::ComposingNormalizerBorrowed::new_nfc()
        .normalize(&path.to_lowercase())
        .into_owned()
}

fn item(entry: &Entry, blobs: &mut usize) -> Result<Item, ManifestError> {
    let path = entry.path.clone();
    let field = |field| ManifestError::Field {
        path: entry.path.clone(),
        field,
    };
    let mode = || match entry.mode {
        Some(mode) if mode <= MAX_MODE => Ok(mode),
        _ => Err(field("mode")),
    };
    let none = |present: bool, name| if present { Err(field(name)) } else { Ok(()) };
    match entry.kind {
        Kind::Dir => {
            none(entry.size.is_some(), "size")?;
            none(entry.sha256.is_some(), "sha256")?;
            none(entry.target.is_some(), "target")?;
            none(entry.source.is_some(), "source")?;
            none(entry.blob.is_some(), "blob")?;
            Ok(Item::Dir {
                path,
                mode: mode()?,
            })
        }
        Kind::Symlink => {
            none(entry.mode.is_some(), "mode")?;
            none(entry.size.is_some(), "size")?;
            none(entry.sha256.is_some(), "sha256")?;
            none(entry.source.is_some(), "source")?;
            none(entry.blob.is_some(), "blob")?;
            let target = entry.target.clone().ok_or_else(|| field("target"))?;
            check_target(&path, &target).map_err(|reason| ManifestError::Target {
                path: entry.path.clone(),
                reason,
            })?;
            Ok(Item::Symlink { path, target })
        }
        Kind::File => {
            none(entry.target.is_some(), "target")?;
            let size = entry
                .size
                .filter(|size| *size <= MAX_FILE)
                .ok_or_else(|| field("size"))?;
            let sha256 = entry
                .sha256
                .as_deref()
                .and_then(decode_sha256)
                .ok_or_else(|| field("sha256"))?;
            let source = entry.source.ok_or_else(|| field("source"))?;
            let content = match source {
                Source::Unchanged => {
                    none(entry.blob.is_some(), "blob")?;
                    Content::Unchanged
                }
                Source::Patch | Source::Full => {
                    let expected = blob_name(*blobs);
                    if entry.blob.as_deref() != Some(expected.as_str()) {
                        return Err(field("blob"));
                    }
                    *blobs += 1;
                    if source == Source::Patch {
                        Content::Patch(expected)
                    } else {
                        Content::Full(expected)
                    }
                }
            };
            Ok(Item::File {
                path,
                mode: mode()?,
                size,
                sha256,
                content,
            })
        }
    }
}

pub(crate) fn decode_sha256(text: &str) -> Option<[u8; 32]> {
    if text.len() != 64
        || !text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return None;
    }
    let mut bytes = [0_u8; 32];
    for (index, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[index * 2..index * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[cfg(test)]
#[path = "manifest_tests.rs"]
mod tests;
