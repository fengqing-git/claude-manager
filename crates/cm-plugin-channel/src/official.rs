//! What the daemon answers only to native plugins of Claude Manager's own developer: calls and
//! events whose names start with [`OFFICIAL_PREFIX`](crate::OFFICIAL_PREFIX), each for one of
//! the permissions below. For any other plugin they are not there (`unavailable`).
//!
//! A granted session lets someone else use Claude Manager on this computer through the plugin.
//! The plugin asks with [`SESSIONS_REQUEST`] and the app asks the person, every time. Once
//! allowed, [`SESSIONS_CHANGED`] names an endpoint on this computer that takes connections of
//! the plugin's own program alone: one for each connection the other side opens. What goes
//! through them is the daemon's protocol for its clients, which the plugin hands on both ways
//! as it is.

pub mod windows;

use std::fmt;

use serde::{Deserialize, Serialize};

/// The permission for granted sessions.
pub const SESSIONS_PERMISSION: &str = "sessions.host";
/// The permission for [`BACKEND_TOKEN`].
pub const BACKEND_TOKEN_PERMISSION: &str = "backend.token";

/// [`RequestSession`] → [`SessionRequested`], without waiting for the person.
pub const SESSIONS_REQUEST: &str = "official.sessions.request";
/// [`EndSession`] → `null`, once its endpoint and connections are gone; also when it had ended.
pub const SESSIONS_END: &str = "official.sessions.end";
/// [`SessionChanged`], for the plugin that asked alone. Whoever subscribes first hears how its
/// latest session is doing, if it had one since the daemon started.
pub const SESSIONS_CHANGED: &str = "official.sessions.changed";
/// `null` → [`BackendToken`], a new one each time.
pub const BACKEND_TOKEN: &str = "official.backend.token";

/// Who would use Claude Manager on this computer, in the plugin's words: shown as plain text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RequestSession {
    /// 1 to 80 characters.
    pub peer_label: String,
    /// One more line for the person deciding, at most 160 characters.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_detail: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionRequested {
    pub grant: String,
    /// When the person has to have decided (RFC 3339).
    pub until: String,
    /// The version of the daemon's protocol for its clients. Connections that speak another are
    /// closed without a word, so compare it with the other side first.
    pub protocol: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EndSession {
    pub grant: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SessionState {
    /// The person has not decided yet.
    Asking,
    /// Allowed; nothing came through the endpoint yet.
    Waiting,
    /// In use, also while the other side is connecting again.
    Active,
    /// Over for good, for [`SessionChanged::reason`].
    Ended,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SessionChanged {
    pub grant: String,
    pub state: SessionState,
    /// When this state ends by itself (RFC 3339); `None` once ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// While waiting or active, where the plugin's program connects, to be used as it is: the
    /// path of a Unix socket, or on Windows the whole name of a named pipe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub endpoint: Option<String>,
    /// Once ended, why, such as `byPerson` or `timeLimit` (`docs/plugins.md` lists them); later
    /// versions may add more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// Stands in for the signed-in member at this plugin's own service on Claude Manager's server,
/// from this computer, for about a quarter of an hour. Keep it in memory only.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BackendToken {
    pub token: String,
    /// RFC 3339.
    pub expires_at: String,
    /// The server's scheme, host and port, without a slash at the end.
    pub server: String,
    /// This computer's id at the server.
    pub device: String,
}

impl fmt::Debug for BackendToken {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("BackendToken")
            .field("expires_at", &self.expires_at)
            .field("server", &self.server)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::{OFFICIAL_PREFIX, RESERVED_PERMISSIONS};

    #[test]
    fn every_name_is_kept_for_official_plugins() {
        for name in [
            SESSIONS_REQUEST,
            SESSIONS_END,
            SESSIONS_CHANGED,
            BACKEND_TOKEN,
        ] {
            assert!(name.starts_with(OFFICIAL_PREFIX), "{name}");
        }
        for permission in [SESSIONS_PERMISSION, BACKEND_TOKEN_PERMISSION] {
            assert!(RESERVED_PERMISSIONS.contains(&permission), "{permission}");
        }
    }

    #[test]
    fn a_change_says_only_what_its_state_has() {
        let waiting = SessionChanged {
            grant: "0b9c".to_owned(),
            state: SessionState::Waiting,
            until: Some("2026-12-20T06:31:12Z".to_owned()),
            endpoint: Some("/run/g4f07a1".to_owned()),
            reason: None,
        };
        assert_eq!(
            serde_json::to_value(&waiting).expect("json"),
            json!({
                "grant": "0b9c",
                "state": "waiting",
                "until": "2026-12-20T06:31:12Z",
                "endpoint": "/run/g4f07a1"
            })
        );
        // A reason this version does not know still reads.
        let ended: SessionChanged =
            serde_json::from_value(json!({"grant": "0b9c", "state": "ended", "reason": "later"}))
                .expect("a change");
        assert_eq!(
            (ended.state, ended.reason.as_deref()),
            (SessionState::Ended, Some("later"))
        );
    }

    #[test]
    fn a_token_never_prints() {
        let token = BackendToken {
            token: "cmpt_secret".to_owned(),
            expires_at: "2026-12-20T06:31:12Z".to_owned(),
            server: "https://example.com".to_owned(),
            device: "1d2c".to_owned(),
        };
        assert!(!format!("{token:?}").contains("secret"));
        assert_eq!(
            serde_json::to_value(&token).expect("json"),
            json!({
                "token": "cmpt_secret",
                "expiresAt": "2026-12-20T06:31:12Z",
                "server": "https://example.com",
                "device": "1d2c"
            })
        );
    }
}
