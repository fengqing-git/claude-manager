//! The account server's JSON (`/v1`, see the backend's `docs/api.md`): requests the daemon
//! sends and answers it reads. Unknown fields are ignored so the server can add some.

use std::collections::BTreeMap;

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::signed::Signed;

/// This computer, as the server lists it among the person's devices.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Device {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) os: String,
    pub(crate) app_version: String,
}

/// `GET /v1/auth/options`, which needs no sign-in. Servers from before signing in in the
/// browser leave `methods` out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuthOptions {
    pub(crate) turnstile: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) methods: Option<cm_proto::SignInMethods>,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CodeRequest {
    pub(crate) email: String,
    pub(crate) purpose: cm_proto::AuthPurpose,
    pub(crate) turnstile_token: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RegisterRequest {
    pub(crate) email: String,
    pub(crate) code: String,
    pub(crate) device: Device,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LoginRequest {
    pub(crate) email: String,
    pub(crate) code: String,
    pub(crate) device: Device,
}

/// Codes, tokens and Turnstile answers never reach logs.
macro_rules! redacted_debug {
    ($($request:ty),+) => {$(
        impl std::fmt::Debug for $request {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.debug_struct(stringify!($request)).finish_non_exhaustive()
            }
        }
    )+};
}

redacted_debug!(CodeRequest, RegisterRequest, LoginRequest, RefreshRequest);

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RefreshRequest {
    pub(crate) refresh_token: String,
    pub(crate) device: Device,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AuthResult {
    pub(crate) access_token: String,
    pub(crate) access_expires_at: Timestamp,
    pub(crate) refresh_token: String,
    pub(crate) me: Me,
}

impl std::fmt::Debug for AuthResult {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("AuthResult")
            .field("access_expires_at", &self.access_expires_at)
            .field("me", &self.me)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum UserStatus {
    Active,
    Banned,
    #[serde(other)]
    Other,
}

/// The signed-in person. The server also sends `plan`, `expiresAt` and `accounts` for
/// earlier versions of the app; this one reads none of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Me {
    pub(crate) id: String,
    pub(crate) email: String,
    pub(crate) username: String,
    #[serde(default)]
    pub(crate) avatar_id: Option<String>,
    pub(crate) status: UserStatus,
    pub(crate) server_time: Timestamp,
    /// The team browser the company turned on for this person: the accounts' browser is
    /// Google Chrome in their own Linux (`docs/browser.md`). Servers from before say nothing.
    #[serde(default)]
    pub(crate) team_browser: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdateMe {
    pub(crate) username: String,
}

/// `{"error": {…}}`, the body of every failed request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ErrorBody {
    pub(crate) error: ErrorDetail,
}

/// `{"error": "code"}`, the shorter body some endpoints answer with.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub(crate) struct PlainErrorBody {
    pub(crate) error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ErrorDetail {
    pub(crate) code: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) message: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) params: BTreeMap<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct NewAccount {
    pub(crate) id: String,
    pub(crate) name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountRename {
    pub(crate) name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ServerAccount {
    pub(crate) id: String,
    pub(crate) name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) created_at: Option<Timestamp>,
}

/// The answer to registering an account. Servers that still sign passes add one for
/// earlier versions of the app; it is ignored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountCreated {
    pub(crate) account: ServerAccount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountList {
    pub(crate) accounts: Vec<ServerAccount>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountRenamed {
    pub(crate) account: ServerAccount,
}

/// `GET /v1/updates`. Its `disabledFeatures` (backend `docs/api.md` §4.19) is passed over: the
/// one feature it could turn off was the daemon's chat engine, which is now the only one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct UpdatesAnswer {
    #[serde(default)]
    pub(crate) latest: Option<LatestRelease>,
    #[serde(default)]
    pub(crate) minimum_version: Option<String>,
    #[serde(default)]
    pub(crate) required: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct LatestRelease {
    pub(crate) version: String,
    #[serde(default)]
    pub(crate) notes: String,
    #[serde(default)]
    pub(crate) published_at: Option<Timestamp>,
    /// Absolute.
    pub(crate) url: String,
    pub(crate) size: u64,
    /// The signed release document as the release script made it.
    pub(crate) release: Signed,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_updates_answer_that_still_turns_features_off_reads_as_any_other() {
        let answer: UpdatesAnswer = serde_json::from_value(serde_json::json!({
            "latest": null,
            "minimumVersion": "0.1.50",
            "required": false,
            "disabledFeatures": {"chatEngine": {"reason": "maintenance"}},
        }))
        .unwrap();
        assert_eq!(answer.minimum_version.as_deref(), Some("0.1.50"));
    }
}
