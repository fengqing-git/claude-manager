//! The store's developers in the app (`docs/plugins.md`〈讓 Claude 一起開發〉): applying to be one
//! (`developer.application`, `developer.apply`), the links and picture the store shows by their
//! name (`developer.profile`, `developer.updateProfile`, `developer.setAvatar`,
//! `developer.removeAvatar`), the developer keys Claude Code outside the app connects to the
//! store with (`developer.keys`, `developer.createKey`, `developer.revokeKey`), and the local
//! developer tools of `cm plugins mcp` (`plugin.devTool`). Only the person at this computer
//! reaches any of it: plugins and paired phones never do.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::plugin::PublisherTier;

/// Longest name shown with a developer's plugins, in characters.
pub const MAX_DEVELOPER_NAME_CHARS: usize = 40;
/// Longest way for the store's staff to reach the person, in characters.
pub const MAX_DEVELOPER_CONTACT_CHARS: usize = 200;
/// Longest link to what the person made before, in characters.
pub const MAX_DEVELOPER_PORTFOLIO_CHARS: usize = 500;
/// Longest reason to become a developer, in characters.
pub const MAX_DEVELOPER_REASON_CHARS: usize = 2000;
/// Longest name of a developer key, in characters.
pub const MAX_DEVELOPER_KEY_NAME_CHARS: usize = 64;
/// The longest a developer key lasts, in days.
pub const MAX_DEVELOPER_KEY_DAYS: u16 = 180;
/// The most developer keys in use at once.
pub const MAX_DEVELOPER_KEYS: usize = 10;
/// Longest link of a developer's profile, in characters.
pub const MAX_DEVELOPER_LINK_CHARS: usize = 500;
/// The largest picture the store takes as a developer's avatar, in bytes.
pub const MAX_DEVELOPER_AVATAR_BYTES: u64 = 5 * 1024 * 1024;
/// The widest and tallest picture the store takes as a developer's avatar, in pixels.
pub const MAX_DEVELOPER_AVATAR_SIDE: u32 = 8192;

/// `developer.application`: the person's newest application and, once they are one, the
/// developer they are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeveloperApplicationState {
    /// `None` when they never applied.
    pub application: Option<DeveloperApplication>,
    pub developer: Option<StoreDeveloper>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeveloperApplication {
    pub id: String,
    pub state: DeveloperApplicationStatus,
    pub display_name: String,
    pub contact: String,
    pub portfolio: Option<String>,
    pub reason: String,
    /// What the store's staff wrote to the person when they turned it down.
    pub note: Option<String>,
    pub created_at: Timestamp,
    pub decided_at: Option<Timestamp>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DeveloperApplicationStatus {
    Pending,
    Approved,
    /// Turned down; the person may apply again.
    Rejected,
}

/// A developer at the store, as their application shows them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StoreDeveloper {
    pub id: String,
    pub name: String,
    pub tier: PublisherTier,
    pub suspended: bool,
}

/// `developer.apply`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyAsDeveloper {
    /// One line, shown with their plugins ([`MAX_DEVELOPER_NAME_CHARS`]).
    pub display_name: String,
    /// One line, only for the store's staff ([`MAX_DEVELOPER_CONTACT_CHARS`]).
    pub contact: String,
    /// One line ([`MAX_DEVELOPER_PORTFOLIO_CHARS`]).
    #[serde(default)]
    pub portfolio: Option<String>,
    /// [`MAX_DEVELOPER_REASON_CHARS`].
    pub reason: String,
}

/// `developer.profile`: the developer, and what the store's plugin pages show by their name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeveloperProfileState {
    pub developer: StoreDeveloper,
    pub profile: DeveloperProfile,
}

/// A developer's links and picture, as the store keeps them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeveloperProfile {
    /// `https://` on a domain name, as the store wrote it.
    pub website: Option<String>,
    /// A page where people get help with the developer's plugins.
    pub support: Option<String>,
    /// The developer's privacy policy.
    pub privacy: Option<String>,
    /// Where the store serves the picture, for `store.image`.
    pub avatar: Option<String>,
}

/// `developer.updateProfile`: the links to change. One left out stays as it is; an empty one
/// comes off.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UpdateDeveloperProfile {
    /// `https://` on a domain name, at most [`MAX_DEVELOPER_LINK_CHARS`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub website: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub support: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub privacy: Option<String>,
}

/// `developer.setAvatar`: a picture on this computer, which the daemon reads and sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetDeveloperAvatar {
    /// The file's path, as the open panel gave it: a PNG, JPEG or WebP of at most
    /// [`MAX_DEVELOPER_AVATAR_BYTES`] and [`MAX_DEVELOPER_AVATAR_SIDE`] pixels a side.
    pub file: String,
}

/// What a developer key lets Claude Code outside the app do at the store.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum DeveloperKeyScope {
    /// Send plugins and versions, follow their reviews, list or pause them, edit their store
    /// pages and the developer's links and picture.
    #[serde(rename = "plugins:write")]
    PluginsWrite,
    /// Read comments and ratings, answer as the author, pin.
    #[serde(rename = "community:reply")]
    CommunityReply,
    /// Read the plugins' numbers.
    #[serde(rename = "stats:read")]
    StatsRead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DeveloperKeyState {
    Active,
    Expired,
    Revoked,
}

/// A developer key as the store lists it: never the key itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeveloperKey {
    pub id: String,
    pub name: String,
    /// The key's first characters, to tell it apart.
    pub prefix: String,
    pub scopes: Vec<DeveloperKeyScope>,
    pub expires_at: Timestamp,
    pub state: DeveloperKeyState,
    pub created_at: Timestamp,
    pub last_used_at: Option<Timestamp>,
    /// Where it was last used from.
    pub last_used_ip: Option<String>,
    pub revoked_at: Option<Timestamp>,
}

/// `developer.createKey`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewDeveloperKey {
    /// One line ([`MAX_DEVELOPER_KEY_NAME_CHARS`]), only for the developer.
    pub name: String,
    /// One to three.
    pub scopes: Vec<DeveloperKeyScope>,
    /// 1 to [`MAX_DEVELOPER_KEY_DAYS`].
    pub expires_in_days: u16,
}

/// A key just made: the only time `secret` is ever told, to show the person once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct CreatedDeveloperKey {
    pub key: DeveloperKey,
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DeveloperKeyTarget {
    pub id: String,
}

/// `plugin.devTool`: one of the local developer tools (`dev_plugin_*`), as `cm plugins mcp`
/// relays a `tools/call`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DevToolCall {
    pub name: String,
    #[serde(default)]
    #[cfg_attr(feature = "ts", ts(type = "unknown"))]
    pub arguments: Value,
}

/// A local developer tool's answer: the `result` of an MCP `tools/call`, one JSON object
/// written out as its text.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DevToolAnswer {
    #[cfg_attr(feature = "ts", ts(type = "unknown"))]
    pub data: Value,
    pub is_error: bool,
}

impl DevToolAnswer {
    /// As MCP's `tools/call` carries it.
    pub fn result(&self) -> Value {
        serde_json::json!({
            "content": [{"type": "text", "text": self.data.to_string()}],
            "structuredContent": self.data,
            "isError": self.is_error,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scopes_are_the_stores_words() {
        let scopes = vec![
            DeveloperKeyScope::PluginsWrite,
            DeveloperKeyScope::CommunityReply,
            DeveloperKeyScope::StatsRead,
        ];
        let text = serde_json::to_string(&scopes).unwrap();
        assert_eq!(text, r#"["plugins:write","community:reply","stats:read"]"#);
        assert_eq!(
            serde_json::from_str::<Vec<DeveloperKeyScope>>(&text).unwrap(),
            scopes
        );
    }

    #[test]
    fn links_left_out_stay_out() {
        let update: UpdateDeveloperProfile = serde_json::from_str(r#"{"support": ""}"#).unwrap();
        assert_eq!(update.support.as_deref(), Some(""));
        assert_eq!(serde_json::to_string(&update).unwrap(), r#"{"support":""}"#);
        assert!(serde_json::from_str::<UpdateDeveloperProfile>(r#"{"avatar": "x"}"#).is_err());
    }

    #[test]
    fn an_answer_is_a_tools_call_result() {
        let answer = DevToolAnswer {
            data: serde_json::json!({"error": {"code": "developer_mode_off"}}),
            is_error: true,
        };
        let result = answer.result();
        assert_eq!(result["isError"], true);
        assert_eq!(
            result["structuredContent"]["error"]["code"],
            "developer_mode_off"
        );
        assert_eq!(
            result["content"][0]["text"],
            r#"{"error":{"code":"developer_mode_off"}}"#
        );
    }
}
