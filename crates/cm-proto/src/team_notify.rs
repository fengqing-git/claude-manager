//! A delegated task as a child of the main account's conversation that handed it out: the app
//! says which conversation that is (`team.adopt`), and what the conversation should hear of
//! its tasks (finished, failed, paused, a message from the helper, what the user told the
//! helper) waits in the daemon until the app delivers it (`team.notifications`,
//! `team.notified`). See `docs/delegation.md`.

use cm_model::InstanceId;
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::TeamJobState;

/// Most notifications kept waiting; the oldest go first.
pub const MAX_TEAM_NOTIFICATIONS: usize = 500;
/// Longest text a notification carries.
pub const MAX_TEAM_NOTIFICATION_CHARS: usize = 4000;
/// Longest Claude Code session id accepted.
pub const MAX_CONVERSATION_ID: usize = 128;

/// Parameters of `team.adopt`: the conversation of the task's main account it was handed out
/// in. The first one wins; naming the same one again is fine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AdoptTeamJob {
    pub job: String,
    /// The main account, by UUID, slot, `claudeN` or name: it must be the task's.
    pub instance: String,
    /// Its Claude Code session id.
    pub conversation: String,
}

/// What a conversation should hear of one of its tasks.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamNotification {
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub id: u64,
    pub job: String,
    pub leader: InstanceId,
    /// The parent conversation; `None` until the app adopted the task.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub conversation: Option<String>,
    pub kind: TeamNotificationKind,
    /// The helper's name.
    pub helper: String,
    pub title: String,
    /// The report's start, why it failed or paused, the helper's message, or what the user
    /// told the helper; at most [`MAX_TEAM_NOTIFICATION_CHARS`].
    pub text: String,
    pub created_at: Timestamp,
    /// Where the task stands now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub state: Option<TeamJobState>,
    /// The task's branch, once it has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub branch: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamNotificationKind {
    Finished,
    Failed,
    Paused,
    Cancelled,
    /// The helper wrote to the main account.
    Message,
    /// The user wrote to the helper in Claude Manager (`team.steer`, `team.reply`): the main
    /// account hears what may change the task.
    UserMessage,
    /// News of the goal's integration branch (a merge stopped, the final checks passed or
    /// failed), told with the task it is about; it wakes 監工 at once.
    Integration,
}

/// Parameters of `team.notified`: notifications the app delivered (or the person dismissed).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamNotified {
    #[cfg_attr(feature = "ts", ts(type = "Array<number>"))]
    pub ids: Vec<u64>,
}

/// Parameters of the `team.taskTools` stream: the tools a task's agent on this computer uses
/// to reach its main account (an MCP connection, as bytes), for the run's token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TeamTaskTools {
    pub job: String,
    pub token: String,
}

/// Result of `team.taskTools`; the MCP connection's bytes follow as DATA frames.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct TeamTaskToolsOpened {}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn notifications_read_as_the_app_expects() {
        let notification = TeamNotification {
            id: 7,
            job: "t1abc".into(),
            leader: "0193a1e8-75b0-7726-8dfa-918eff133249".parse().unwrap(),
            conversation: Some("5f0c7d2e-1111".into()),
            kind: TeamNotificationKind::Message,
            helper: "Demo1".into(),
            title: "Fix login".into(),
            text: "Please assign me the docs too".into(),
            created_at: "2026-11-17T10:00:00Z".parse().unwrap(),
            state: None,
            branch: None,
        };
        let value = serde_json::to_value(&notification).unwrap();
        assert_eq!(value["kind"], "message");
        assert_eq!(value["createdAt"], "2026-11-17T10:00:00Z");
        assert!(value.get("state").is_none() && value.get("branch").is_none());
        let back: TeamNotification = serde_json::from_value(value).unwrap();
        assert_eq!(back, notification);
        let told = TeamNotification {
            kind: TeamNotificationKind::UserMessage,
            state: Some(TeamJobState::Working),
            branch: Some("cm/demo1/t1abc".into()),
            ..notification
        };
        let value = serde_json::to_value(&told).unwrap();
        assert_eq!(value["kind"], "user_message");
        assert_eq!(value["state"], "working");
        assert_eq!(value["branch"], "cm/demo1/t1abc");
        let notified: TeamNotified = serde_json::from_value(json!({"ids": [1, 2]})).unwrap();
        assert_eq!(notified.ids, [1, 2]);
    }
}
