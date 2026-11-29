//! The tasks each live conversation of the daemon's engine runs, for the app's sidebar (`gui`
//! clients only): `chat.runningTasks` reads one account's, and the `chat.tasks` event tells a
//! conversation's whole list whenever what it shows changed, at most every
//! [`RUNNING_TASKS_EVERY`] unless a task started or ended.

use std::time::Duration;

pub use cm_chat_proto::desktop::DesktopRunningTask;

use cm_chat_proto::{ChatRef, InstanceId};
use serde::{Deserialize, Serialize};

/// A conversation's running tasks are told at most this often while only their latest calls
/// or models change.
pub const RUNNING_TASKS_EVERY: Duration = Duration::from_secs(2);

/// Parameters of `chat.runningTasks`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunningTasksQuery {
    pub instance: InstanceId,
}

/// One live conversation's running tasks, oldest first; empty once none runs or the
/// conversation is no longer live.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct ChatRunningTasks {
    pub chat: ChatRef,
    pub tasks: Vec<DesktopRunningTask>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn the_query_names_one_account_and_nothing_else() {
        let instance = "0194e3a0-0000-7000-8000-000000000001";
        let query: RunningTasksQuery =
            serde_json::from_value(json!({ "instance": instance })).unwrap();
        assert_eq!(query.instance.to_string(), instance);
        assert!(
            serde_json::from_value::<RunningTasksQuery>(
                json!({ "instance": instance, "limit": 5 })
            )
            .is_err()
        );
        assert!(serde_json::from_value::<RunningTasksQuery>(json!({})).is_err());
    }
}
