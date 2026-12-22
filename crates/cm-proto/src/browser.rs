use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

use crate::ApiError;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum BrowserState {
    #[default]
    Stopped,
    Starting,
    Running,
    Stopping,
    Blocked,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum BrowserUnavailableReason {
    CoreMissing,
    CoreInvalid,
    IsolationUnavailable,
    UnsupportedPlatform,
    ProxyUnavailable,
    IdentityCorrupt,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct BrowserStatus {
    pub instance: InstanceId,
    pub state: BrowserState,
    pub unavailable: Option<BrowserUnavailableReason>,
    pub error: Option<ApiError>,
    pub fingerprint_version: u32,
}

impl BrowserStatus {
    pub fn stopped(instance: InstanceId) -> Self {
        Self {
            instance,
            state: BrowserState::Stopped,
            unavailable: None,
            error: None,
            fingerprint_version: 1,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenBrowser {
    pub instance: InstanceId,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub url: Option<String>,
}

impl std::fmt::Debug for OpenBrowser {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpenBrowser")
            .field("instance", &self.instance)
            .field("has_url", &self.url.is_some())
            .finish()
    }
}

/// A file of a folder shared with the account, for its own browser to show.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenBrowserFile {
    pub instance: InstanceId,
    /// Its path on this computer.
    pub path: String,
}

impl std::fmt::Debug for OpenBrowserFile {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OpenBrowserFile")
            .field("instance", &self.instance)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_never_contains_the_sign_in_page_or_its_tokens() {
        let request = OpenBrowser {
            instance: InstanceId::generate(),
            url: Some("https://claude.ai/oauth?state=TEST-SECRET".into()),
        };
        let debug = format!("{request:?}");
        assert!(!debug.contains("TEST-SECRET"));
        assert!(!debug.contains("claude.ai"));
        assert!(debug.contains("has_url: true"));
    }

    #[test]
    fn debug_never_contains_a_files_path() {
        let request = OpenBrowserFile {
            instance: InstanceId::generate(),
            path: "/work/TEST-SECRET.html".into(),
        };
        assert!(!format!("{request:?}").contains("TEST-SECRET"));
    }
}
