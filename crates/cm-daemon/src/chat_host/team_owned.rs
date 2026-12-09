//! Hosts that run a conversation of the crew's own, a goal's 駕駛員 (`crate::crew::lead`) or a
//! task's member (`crate::crew::engine`): the daemon makes and ends them itself, and no account's
//! `chatHost.list` or `chatHost.changed` shows them (`docs/crew.md`〈執行〉).

use cm_proto::{ApiError, ChatRecord, ErrorCode};

const MADE_FOR: &str = "madeFor";
const TEAM: &str = "team";
const TASK: &str = "task";

/// How many members' conversations may run at once, besides the person's own chats. A goal's
/// 駕駛員 is not counted: the lead cards bound those, and members must never keep it out.
pub(crate) const MAX_MEMBER_HOSTS: usize = 64;

const LIMIT: &str = "limit";
const MEMBER_CHATS: &str = "member_chats";

/// Why no host can be made for one more member.
pub(crate) fn members_full() -> ApiError {
    ApiError::new(
        ErrorCode::Busy,
        format!("at most {MAX_MEMBER_HOSTS} members' conversations can run at once"),
    )
    .with_param(LIMIT, MEMBER_CHATS)
}

/// Whether `error` is [`members_full`]: nothing is wrong with the account or the task.
pub(crate) fn is_members_full(error: &ApiError) -> bool {
    error.param(LIMIT) == Some(MEMBER_CHATS)
}

/// The record of a host made for goal `goal` of team `team`.
pub(crate) fn record(team: &str, goal: &str) -> ChatRecord {
    ChatRecord(serde_json::json!({ MADE_FOR: TEAM, "team": team, "goal": goal }))
}

/// The record of a host made for task `task` of goal `goal`, in project `project`.
pub(crate) fn member_record(project: &str, goal: &str, task: &str) -> ChatRecord {
    ChatRecord(serde_json::json!({ MADE_FOR: TEAM, "team": project, "goal": goal, TASK: task }))
}

/// Whether a host with `record` runs a task's member.
pub(crate) fn is_members(record: &ChatRecord) -> bool {
    is_teams(record) && record.0.get(TASK).is_some()
}

/// Whether a host with `record` runs a team's conversation.
pub(crate) fn is_teams(record: &ChatRecord) -> bool {
    record.0.get(MADE_FOR).and_then(|made| made.as_str()) == Some(TEAM)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_teams_record_is_taken_for_one() {
        assert!(is_teams(&record("gab123", "oab123")));
        assert!(is_teams(&member_record("gab123", "oab123", "tab123")));
        assert!(is_members(&member_record("gab123", "oab123", "tab123")));
        assert!(!is_members(&record("gab123", "oab123")));
        assert!(!is_teams(&ChatRecord(
            serde_json::json!({"madeFor": "phone"})
        )));
        assert!(!is_teams(&ChatRecord(
            serde_json::json!({"v": 2, "tab": "t1"})
        )));
    }
}
