//! Releases of the app as the account server knows them: what `/v1/updates` answers (apps
//! from before GitHub Releases still download its `latest`; newer ones read only the minimum
//! version and the features turned off), the files under `/downloads`, and the minimum version
//! below which the account endpoints answer `update_required` (426).

use std::sync::Arc;

use ed25519_dalek::SigningKey;
use hyper::StatusCode;
use serde_json::json;
use sha2::{Digest, Sha256};

use super::failure::Failure;
use super::http::{Call, Reply};
use super::state::State;
use crate::auth::signed::{ReleasePayload, Signed, VERSION};
use crate::update::version::Version;

pub(super) struct Release {
    pub(super) platform: String,
    pub(super) version: Version,
    pub(super) file: String,
    pub(super) bytes: Arc<Vec<u8>>,
    pub(super) notes: String,
    pub(super) document: Signed,
    pub(super) published: bool,
}

/// What the fake does to the next download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Sabotage {
    /// Ends the response after this many bytes.
    CutAfter(usize),
    /// Serves bytes that differ from the signed release.
    Tamper,
}

/// As the release pipeline names it.
pub(super) fn file_name(version: &str, platform: &str) -> String {
    if platform.starts_with("windows") {
        format!("Claude-Manager-{version}-{platform}-setup.exe")
    } else {
        format!("Claude-Manager-{version}-{platform}.zip")
    }
}

pub(super) fn sign(
    key: &SigningKey,
    version: &str,
    platform: &str,
    bytes: &[u8],
    now: jiff::Timestamp,
) -> Signed {
    let payload = ReleasePayload {
        v: VERSION,
        typ: "release".into(),
        version: version.into(),
        platform: platform.into(),
        file: file_name(version, platform),
        size: bytes.len() as u64,
        sha256: Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        created_at: now,
    };
    let id = crate::auth::keys::key_id(&key.verifying_key().to_bytes());
    Signed::sign(&payload, &id, key)
}

/// `GET /v1/updates?platform=…&version=…`.
pub(super) fn updates(state: &State, call: &Call, origin: &str) -> Result<Reply, Failure> {
    let platform = call
        .query("platform")
        .filter(|platform| super::routes::PLATFORMS.contains(&platform.as_str()))
        .ok_or_else(|| Failure::invalid("platform must be macos-arm64 or windows-x64"))?;
    let version = call
        .query("version")
        .and_then(|version| Version::parse(&version))
        .ok_or_else(|| Failure::invalid("version must be MAJOR.MINOR.PATCH"))?;
    let latest = state
        .releases
        .iter()
        .filter(|release| release.published && release.platform == platform)
        .filter(|release| release.version > version)
        .max_by_key(|release| release.version)
        .map(|release| {
            json!({
                "version": release.version.to_string(),
                "notes": release.notes,
                "publishedAt": state.now(),
                "url": format!("{origin}/downloads/{platform}/{}/{}", release.version, release.file),
                "size": release.bytes.len(),
                "release": release.document,
            })
        });
    let minimum = state.minimum.get(&platform).cloned();
    let required = minimum
        .as_deref()
        .is_some_and(|minimum| crate::update::version::is_below(version, minimum));
    let mut answer = json!({
        "latest": latest,
        "minimumVersion": minimum,
        "required": required,
    });
    if let Some(disabled) = &state.disabled_features {
        answer["disabledFeatures"] = disabled.clone();
    }
    Reply::json(&answer)
}

/// `GET /downloads/<platform>/<version>/<file>`, with `Range: bytes=N-`.
pub(super) fn download(
    state: &mut State,
    call: &Call,
    platform: &str,
    version: &str,
    file: &str,
) -> Result<Reply, Failure> {
    let release = state
        .releases
        .iter()
        .find(|release| {
            release.published
                && release.platform == platform
                && release.version.to_string() == version
                && release.file == file
        })
        .ok_or_else(Failure::not_found)?;
    let mut bytes = release.bytes.as_ref().clone();
    let start = call
        .header("range")
        .and_then(|range| range.strip_prefix("bytes="))
        .and_then(|range| range.strip_suffix('-'))
        .and_then(|start| start.parse::<usize>().ok());
    match state.sabotage.take() {
        Some(Sabotage::Tamper) => {
            if let Some(last) = bytes.last_mut() {
                *last ^= 0xff;
            }
        }
        Some(Sabotage::CutAfter(length)) => bytes.truncate(length),
        None => {}
    }
    let total = release.bytes.len();
    match start {
        Some(start) if start >= total => Err(Failure::invalid("range not satisfiable")
            .with_status(StatusCode::RANGE_NOT_SATISFIABLE)),
        Some(start) => Ok(Reply::Download {
            bytes: bytes.get(start..).unwrap_or_default().to_vec(),
            range: Some((start, total)),
        }),
        None => Ok(Reply::Download { bytes, range: None }),
    }
}

/// Answers `update_required` for every `/v1` endpoint but the updates, plans and
/// announcements when the app is below the minimum; requests without the version and
/// platform headers are never refused.
pub(super) fn enforce_minimum(state: &State, call: &Call) -> Result<(), Failure> {
    let path = call.path.as_str();
    let is_open = ["/v1/updates", "/v1/plans", "/v1/announcements"].contains(&path);
    if !path.starts_with("/v1/") || is_open {
        return Ok(());
    }
    let platform = match call.header("x-cm-platform") {
        Some("macos") => "macos-arm64",
        Some("windows") => "windows-x64",
        _ => return Ok(()),
    };
    let Some(minimum) = state.minimum.get(platform) else {
        return Ok(());
    };
    let Some(version) = call.header("x-cm-app-version") else {
        return Ok(());
    };
    let is_below = Version::parse(version)
        .is_none_or(|version| crate::update::version::is_below(version, minimum));
    if is_below {
        Err(
            Failure::new("update_required", "this version is no longer supported")
                .with_param("minimumVersion", minimum),
        )
    } else {
        Ok(())
    }
}
