//! App updates: `update.*` and the `update.changed` event. The daemon checks the account
//! server for a newer release, downloads it, and verifies it with the release keys built into
//! the app; the app shell installs it, since that replaces the app and the daemon themselves.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// What the daemon knows about updates.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// This app's version.
    pub current: String,
    /// The newest published release, when it is newer than this app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub latest: Option<UpdateRelease>,
    /// This version is below the minimum: the app must be updated before it can be used.
    pub required: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub minimum_version: Option<String>,
    pub state: UpdateState,
    /// When the server last answered a check.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub checked_at: Option<Timestamp>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateRelease {
    pub version: String,
    /// Release notes in the language the daemon asked for.
    pub notes: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub published_at: Option<Timestamp>,
    /// Bytes to download.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub size: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum UpdateState {
    /// Nothing under way; `latest` says whether there is something to download.
    Idle,
    Checking,
    /// `latest` can be downloaded.
    Available,
    Downloading {
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        received: u64,
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        total: u64,
    },
    /// `latest` is downloaded and verified; the app can install it.
    Ready,
    /// The last check or download failed.
    Failed {
        error: ApiError,
    },
}

/// The verified download of `update.file`, for the app shell that installs it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct UpdateFile {
    pub version: String,
    /// `macos-arm64` or `windows-x64`.
    pub platform: String,
    /// Absolute path of the zip (macOS) or the setup program (Windows), or of the patch.
    pub path: String,
    /// Lowercase hex.
    pub sha256: String,
    /// A patch (`.cmpatch`) for this version, not the whole release: what it applies to. When
    /// it doesn't apply, `update.withoutPatch` downloads the whole release instead.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub patch_from: Option<String>,
}
