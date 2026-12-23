//! Reading what a later version may have added: a window may be older than the daemon it operates
//! on another computer (`docs/desktop.md`, 外接視窗).

use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// Reads a value this version does not know as left out, so that what holds it still reads.
pub(crate) fn or_none<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::{Value, json};

    use crate::{
        CrewGoal, CrewStop, CrewStopCause, CrewStopReason, CrewTaskPage, CrewTaskState,
        TeamHandoverCause,
    };

    const AT: &str = "2026-12-23T06:00:00Z";

    fn stopped(id: &str, stop: &Value) -> Value {
        json!({
            "id": id, "goal": "o1a2b3", "project": "g1a2b3", "title": "Do it",
            "memberName": "Front", "worker": {"agent": "a7k2"}, "workerName": "Codex",
            "state": "stopped", "next": "lead", "stop": stop, "workspace": "own",
            "input": {"isLive": false, "canContinue": true}, "createdAt": AT, "since": AT,
        })
    }

    #[test]
    fn tasks_stopped_for_what_a_later_version_added_still_read() {
        let page = json!({
            "tasks": [
                stopped("t00001", &json!({"reason": "error", "detail": "Gone", "cause": "network"})),
                stopped("t00002", &json!({"reason": "error", "detail": "Wet", "cause": "flooded"})),
                stopped("t00003", &json!({"reason": "by_the_tide", "detail": "Wet"})),
            ],
            "total": 3,
        });
        let page: CrewTaskPage = serde_json::from_value(page).unwrap();
        let stop = |detail: &str, cause| {
            Some(CrewStop {
                reason: CrewStopReason::Error,
                detail: Some(detail.into()),
                cause,
                plugin: None,
            })
        };
        let stops: Vec<Option<CrewStop>> =
            page.tasks.iter().map(|task| task.stop.clone()).collect();
        assert_eq!(
            stops,
            [
                stop("Gone", Some(CrewStopCause::Network)),
                stop("Wet", None),
                None
            ]
        );
        assert!(
            page.tasks
                .iter()
                .all(|task| task.state == CrewTaskState::Stopped)
        );
    }

    #[test]
    fn a_goal_that_changed_leads_for_a_later_versions_cause_still_reads() {
        let lead = json!({"worker": {"agent": "a7k2"}, "name": "Work"});
        let goal: CrewGoal = serde_json::from_value(json!({
            "id": "o1a2b3", "project": "g1a2b3", "title": "Do it", "folder": "/Users/me/app",
            "state": "idle", "createdAt": AT, "updatedAt": AT,
            "counts": {"needsYou": 0, "working": 0, "waiting": 0, "forLead": 0, "closed": 0},
            "delay": {"reason": "handover", "since": AT, "cause": "flooded"},
            "leadChanges": [
                {"to": lead, "cause": "usage_limit", "at": AT},
                {"to": lead, "cause": "flooded", "at": AT},
            ],
        }))
        .unwrap();
        let causes: Vec<_> = goal
            .lead_changes
            .iter()
            .map(|change| change.cause)
            .collect();
        assert_eq!(causes, [Some(TeamHandoverCause::UsageLimit), None]);
        assert_eq!(goal.delay.map(|delay| delay.cause), Some(None));
    }
}
