//! Granted sessions as the app sees them (`plugin.grant*`, `docs/plugins.md`〈授權會話〉):
//! someone else uses Claude Manager on this computer through an official plugin. The person
//! allows each one, sees it while it lasts and may end it at any time. Neither plugins nor the
//! sessions themselves reach any of this.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Most characters of who a granted session is for.
pub const MAX_GRANT_PEER_LABEL_CHARS: usize = 80;
/// Most characters of the line about them that the person deciding sees.
pub const MAX_GRANT_PEER_DETAIL_CHARS: usize = 160;
/// How many records `plugin.grantLog` answers unless told otherwise.
pub const PLUGIN_GRANT_LOG: u32 = 50;
/// The most records `plugin.grantLog` answers.
pub const MAX_PLUGIN_GRANT_LOG: u32 = 200;

/// `plugin.grants`: the granted sessions that have not ended, at most one for now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginGrants {
    pub grants: Vec<PluginGrant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginGrantState {
    /// Waiting for the person to allow or refuse it.
    Asking,
    /// Allowed; the other side has not connected yet.
    Waiting,
    /// In use, also while the other side is connecting again.
    Active,
}

/// One granted session. The names and `peer_*` are other people's words: show them as plain
/// text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginGrant {
    pub id: String,
    /// The plugin's id in the store, as [`crate::InstalledPlugin::id`].
    pub plugin: String,
    pub slug: String,
    /// The plugin's name in the app's language.
    pub name: String,
    /// Who it is for, in one line.
    pub peer_label: String,
    /// One more line about them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub peer_detail: Option<String>,
    pub state: PluginGrantState,
    /// Whether the other side is connected now; `active` without it, the connection was lost
    /// and may come back.
    pub connected: bool,
    pub requested_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub allowed_at: Option<Timestamp>,
    /// When the other side first connected.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub started_at: Option<Timestamp>,
    /// When its state ends by itself: the person has to have decided, the other side to have
    /// connected, or the session is over.
    pub until: Timestamp,
}

/// Why a granted session ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum PluginGrantEnd {
    /// The person refused it.
    Refused,
    /// The person did not decide in time.
    Unanswered,
    /// The other side did not connect in time.
    Unused,
    /// The plugin ended it or took its request back.
    ByPlugin,
    /// The person at this computer ended it.
    ByPerson,
    /// No window of the app was open here any more, to show it and to end it from.
    AppClosed,
    /// It reached the longest a session may last.
    TimeLimit,
    /// Its endpoint could not be opened.
    Failed,
    /// The plugin's program ended.
    PluginStopped,
    PluginUpdated,
    PluginDisabled,
    PluginRemoved,
    /// The store's blocklist stops the plugin.
    PluginBlocked,
    /// The member signed out, or someone else signed in.
    SignedOut,
    /// The daemon stopped or started again.
    DaemonStopped,
    /// What an older app makes of a newer reason.
    #[serde(other)]
    Other,
}

/// A granted session in this computer's records: who and when, never what they did beyond the
/// names of the methods they were refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginGrantRecord {
    pub id: String,
    pub plugin: String,
    pub slug: String,
    /// The plugin's name when it asked.
    pub name: String,
    pub peer_label: String,
    pub requested_at: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub allowed_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub started_at: Option<Timestamp>,
    /// `None` while it has not ended.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub reason: Option<PluginGrantEnd>,
    /// How many connections the other side made in all.
    pub connections: u32,
    /// The methods it was refused, most often first.
    pub refused: Vec<PluginGrantRefusal>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginGrantRefusal {
    /// The method's name, or its group such as `plugin.*` when there is no such method.
    pub method: String,
    pub count: u32,
}

/// `plugin.grantAnswer`: the person's decision. Refusing always counts: a session another
/// window allowed ends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerPluginGrant {
    pub grant: String,
    pub allow: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginGrantTarget {
    pub grant: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PluginGrantLogQuery {
    /// 1 to [`MAX_PLUGIN_GRANT_LOG`]; [`PLUGIN_GRANT_LOG`] when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub limit: Option<u32>,
}

/// The `plugin.grantsChanged` event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginGrantsChanged {
    /// As `plugin.grants` answers now, whole.
    pub grants: Vec<PluginGrant>,
    /// The one that ended just now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub ended: Option<PluginGrantRecord>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn a_session_says_only_what_happened_so_far() {
        let grant = PluginGrant {
            id: "0b9c2f5e-3c53-4f0e-9a3c-7d1f0c6a2b11".into(),
            plugin: "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10".into(),
            slug: "sample-plugin".into(),
            name: "Sample plugin".into(),
            peer_label: "Chen".into(),
            peer_detail: None,
            state: PluginGrantState::Asking,
            connected: false,
            requested_at: "2026-12-20T06:00:00Z".parse().unwrap(),
            allowed_at: None,
            started_at: None,
            until: "2026-12-20T06:01:30Z".parse().unwrap(),
        };
        let value = serde_json::to_value(&grant).unwrap();
        assert_eq!(
            value,
            json!({
                "id": "0b9c2f5e-3c53-4f0e-9a3c-7d1f0c6a2b11",
                "plugin": "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10",
                "slug": "sample-plugin",
                "name": "Sample plugin",
                "peerLabel": "Chen",
                "state": "asking",
                "connected": false,
                "requestedAt": "2026-12-20T06:00:00Z",
                "until": "2026-12-20T06:01:30Z",
            })
        );
        assert_eq!(serde_json::from_value::<PluginGrant>(value).unwrap(), grant);
    }

    #[test]
    fn a_newer_reason_still_reads() {
        assert_eq!(
            serde_json::from_value::<PluginGrantEnd>(json!("somethingNew")).unwrap(),
            PluginGrantEnd::Other
        );
        assert_eq!(
            serde_json::to_value(PluginGrantEnd::TimeLimit).unwrap(),
            json!("timeLimit")
        );
    }

    #[test]
    fn an_answer_takes_nothing_else() {
        let extra = json!({"grant": "a", "allow": true, "always": true});
        assert!(serde_json::from_value::<AnswerPluginGrant>(extra).is_err());
    }
}
