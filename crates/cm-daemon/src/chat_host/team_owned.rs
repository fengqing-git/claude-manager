//! Hosts that run a team's 監工 main conversation (`crate::lead`): the daemon makes and ends
//! them itself, and no account's `chatHost.list` or `chatHost.changed` shows them
//! (`docs/role-teams.md`〈不出現在帳號頁〉).

use cm_proto::ChatRecord;

const MADE_FOR: &str = "madeFor";
const TEAM: &str = "team";

/// The record of a host made for goal `goal` of team `team`.
pub(crate) fn record(team: &str, goal: &str) -> ChatRecord {
    ChatRecord(serde_json::json!({ MADE_FOR: TEAM, "team": team, "goal": goal }))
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
        assert!(!is_teams(&ChatRecord(
            serde_json::json!({"madeFor": "phone"})
        )));
        assert!(!is_teams(&ChatRecord(
            serde_json::json!({"v": 2, "tab": "t1"})
        )));
    }
}
