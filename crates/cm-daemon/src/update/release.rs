//! The newest release as its signed pointer on the release site describes it
//! (`latest-<platform>.json`): verified with the release keys built into the app (never the
//! account server's), for this platform, with the one file name a release of that version can
//! have. The download address is built here from the repository and the version, never read
//! from anywhere. The pointer may also list patches from a few earlier versions
//! (`docs/release.md` 〈增量更新〉), named the same way; a list that doesn't check out is
//! ignored, since the whole release still is there.

use std::collections::BTreeMap;

use cm_model::Language;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use url::Url;

use super::version::Version;
use crate::auth::signed::{Signed, SignedError, Versioned};
use crate::releases::ReleaseConfig;

/// Larger than any build of the app.
pub(crate) const MAX_SIZE: u64 = 4 << 30;
/// The most patches a pointer lists.
pub(crate) const MAX_PATCHES: usize = 5;
/// Longest release notes in one language, in characters.
pub(crate) const MAX_NOTES: usize = 8000;
/// The languages notes are written in; Japanese readers get the English ones.
const NOTE_LANGUAGES: [&str; 3] = ["zh-TW", "zh-CN", "en"];

/// The signed pointer's payload (`typ: "latest"`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LatestPayload {
    pub(crate) v: u32,
    pub(crate) typ: String,
    pub(crate) version: String,
    /// `macos-arm64` or `windows-x64`.
    pub(crate) platform: String,
    /// The download's file name.
    pub(crate) file: String,
    pub(crate) size: u64,
    /// Lowercase hex.
    pub(crate) sha256: String,
    pub(crate) created_at: Timestamp,
    /// Plain text by language (`zh-TW`, `zh-CN`, `en`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) notes: Option<BTreeMap<String, String>>,
    /// Patches to this version from earlier ones. Apps before 0.1.55 ignore the field.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) patches: Option<Vec<PatchPayload>>,
}

/// One of the pointer's `patches`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PatchPayload {
    /// The version it applies to.
    pub(crate) from: String,
    pub(crate) file: String,
    pub(crate) size: u64,
    /// Lowercase hex.
    pub(crate) sha256: String,
}

impl Versioned for LatestPayload {
    const TYP: &'static str = "latest";

    fn version(&self) -> u32 {
        self.v
    }

    fn typ(&self) -> &str {
        &self.typ
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub(crate) enum ReleaseError {
    #[error("the release pointer does not verify: {0}")]
    Signature(#[from] SignedError),
    #[error("the release is for {0}")]
    Platform(String),
    #[error("the release has an unusable {0}")]
    Invalid(&'static str),
}

/// A release whose pointer verified.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedRelease {
    pub(crate) version: Version,
    pub(crate) notes: ReleaseNotes,
    pub(crate) published_at: Timestamp,
    /// The zip or the setup program.
    pub(crate) whole: ReleaseFile,
    pub(crate) patches: Vec<VerifiedPatch>,
}

/// One file of the release, as the signed pointer describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ReleaseFile {
    pub(crate) url: Url,
    pub(crate) file: String,
    pub(crate) size: u64,
    pub(crate) sha256: [u8; 32],
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct VerifiedPatch {
    pub(crate) from: Version,
    pub(crate) file: ReleaseFile,
}

impl ReleaseFile {
    pub(crate) fn sha256_hex(&self) -> String {
        hex(&self.sha256)
    }
}

impl VerifiedRelease {
    /// The patch an app of version `current` on `platform` can apply, if the release has one.
    pub(crate) fn patch_for(&self, current: Version, platform: &str) -> Option<&VerifiedPatch> {
        if !applies_patches(platform) {
            return None;
        }
        self.patches.iter().find(|patch| patch.from == current)
    }
}

/// Whether the app shell on `platform` applies patches; elsewhere the whole release is always
/// downloaded. On Windows the patch is a setup program that updates the installation in place.
pub(crate) fn applies_patches(platform: &str) -> bool {
    matches!(platform, "macos-arm64" | "windows-x64")
}

/// What changed, by language.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ReleaseNotes(BTreeMap<&'static str, String>);

impl ReleaseNotes {
    fn new(notes: Option<BTreeMap<String, String>>) -> Self {
        let mut notes = notes.unwrap_or_default();
        Self(
            NOTE_LANGUAGES
                .into_iter()
                .filter_map(|language| {
                    let text = notes.remove(language)?;
                    let text: String = text.trim().chars().take(MAX_NOTES).collect();
                    (!text.is_empty()).then_some((language, text))
                })
                .collect(),
        )
    }

    /// In `language`, or the closest one written.
    pub(crate) fn pick(&self, language: Language) -> String {
        let order: [&str; 3] = match language {
            Language::ZhTw => ["zh-TW", "zh-CN", "en"],
            Language::ZhCn => ["zh-CN", "zh-TW", "en"],
            Language::En | Language::Ja => ["en", "zh-TW", "zh-CN"],
        };
        order
            .iter()
            .find_map(|language| self.0.get(language))
            .cloned()
            .unwrap_or_default()
    }
}

/// The release `pointer` names, for `platform`.
pub(crate) fn verify(
    pointer: &Signed,
    releases: &ReleaseConfig,
    platform: &str,
) -> Result<VerifiedRelease, ReleaseError> {
    let document: LatestPayload = pointer.open(releases.keys())?;
    if document.platform != platform {
        return Err(ReleaseError::Platform(document.platform));
    }
    let version = Version::parse(&document.version).ok_or(ReleaseError::Invalid("version"))?;
    if document.size == 0 || document.size > MAX_SIZE {
        return Err(ReleaseError::Invalid("size"));
    }
    if Some(&document.file) != file_name(version, platform).as_ref() {
        return Err(ReleaseError::Invalid("file name"));
    }
    let sha256 = decode_sha256(&document.sha256).ok_or(ReleaseError::Invalid("digest"))?;
    let url = releases
        .download_url(&format!("v{version}"), &document.file)
        .ok_or(ReleaseError::Invalid("address"))?;
    let whole = ReleaseFile {
        url,
        file: document.file,
        size: document.size,
        sha256,
    };
    let patches = match document.patches {
        Some(listed) => {
            patches(listed, version, platform, &whole, releases).unwrap_or_else(|reason| {
                tracing::warn!(%version, reason, "ignoring the release's patches");
                Vec::new()
            })
        }
        None => Vec::new(),
    };
    Ok(VerifiedRelease {
        version,
        notes: ReleaseNotes::new(document.notes),
        published_at: document.created_at,
        whole,
        patches,
    })
}

/// The pointer's patches, each from a distinct older version, named as the release names it,
/// and smaller than the whole release.
fn patches(
    listed: Vec<PatchPayload>,
    version: Version,
    platform: &str,
    whole: &ReleaseFile,
    releases: &ReleaseConfig,
) -> Result<Vec<VerifiedPatch>, &'static str> {
    if listed.len() > MAX_PATCHES {
        return Err("too many patches");
    }
    let mut checked: Vec<VerifiedPatch> = Vec::with_capacity(listed.len());
    for patch in listed {
        let from = Version::parse(&patch.from).ok_or("a version")?;
        if from >= version || checked.iter().any(|earlier| earlier.from == from) {
            return Err("a version");
        }
        if Some(&patch.file) != patch_file_name(version, platform, from).as_ref() {
            return Err("a file name");
        }
        if patch.size == 0 || patch.size > whole.size {
            return Err("a size");
        }
        let sha256 = decode_sha256(&patch.sha256).ok_or("a digest")?;
        let url = releases
            .download_url(&format!("v{version}"), &patch.file)
            .ok_or("an address")?;
        checked.push(VerifiedPatch {
            from,
            file: ReleaseFile {
                url,
                file: patch.file,
                size: patch.size,
                sha256,
            },
        });
    }
    Ok(checked)
}

/// The one name a release of `version` has on `platform`.
pub(crate) fn file_name(version: Version, platform: &str) -> Option<String> {
    match platform {
        "macos-arm64" => Some(format!("Claude-Manager-{version}-macos-arm64.zip")),
        "windows-x64" => Some(format!("Claude-Manager-{version}-windows-x64-setup.exe")),
        _ => None,
    }
}

/// The one name a patch from `from` to `version` has on `platform`.
pub(crate) fn patch_file_name(version: Version, platform: &str, from: Version) -> Option<String> {
    match platform {
        "macos-arm64" => Some(format!(
            "Claude-Manager-{version}-macos-arm64-from-{from}.cmpatch"
        )),
        "windows-x64" => Some(format!(
            "Claude-Manager-{version}-windows-x64-from-{from}-patch.exe"
        )),
        _ => None,
    }
}

fn decode_sha256(text: &str) -> Option<[u8; 32]> {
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
#[path = "release_tests.rs"]
mod tests;
