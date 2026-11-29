//! Work orders (`docs/delegation.md`〈工單〉): what a task carries beyond a run — its number,
//! priority, queue rank, eligibility, dependencies, text and review rounds — and how it is
//! stored. The scheduler (`super::scheduler`) starts waiting tasks.

pub(super) mod attempts;
pub(super) mod checks;
pub(super) mod handlers;
pub(super) mod history;
pub(super) mod queue;
pub(super) mod refs;
mod rests;
pub(super) mod retry;
pub(super) mod review;
pub(super) mod watch;

use cm_model::InstanceId;
use cm_proto::{
    TeamCreated, TeamEligibility, TeamHistoryEntry, TeamJob, TeamJobState, TeamPriority,
    TeamSpeaker,
};
use jiff::Timestamp;

use super::Team;

/// Ranks of new tasks are their creation time in milliseconds times this, plus their place
/// in the call that created them: room to move a task between two others.
pub(super) const RANK_SPACING: i64 = 1024;

/// What a work order keeps that clients do not see on `TeamJob`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(in crate::team) struct Order {
    /// The main account's working folder that handed it out (its conversation's folder), on
    /// this computer.
    pub(super) origin_cwd: Option<String>,
    /// What a task that has not started yet starts from.
    pub(super) base_ref: Option<String>,
    /// The task as handed out, and how it will be judged.
    pub(super) spec: Option<String>,
    pub(super) criteria: Option<String>,
    /// The model and effort the task itself asked for; `TeamJob::model` and `effort` say what
    /// its runs used. A team's task starts each run on its member's in the role, else on
    /// these, else on its role's (`roles::choice`).
    pub(in crate::team) model: Option<String>,
    pub(in crate::team) effort: Option<String>,
}

/// The rank of the `index`th task created at `now`: after every task created before.
pub(super) fn new_rank(now: Timestamp, index: usize) -> i64 {
    now.as_millisecond()
        .saturating_mul(RANK_SPACING)
        .saturating_add(i64::try_from(index).unwrap_or(i64::MAX))
}

impl Team {
    /// Reserves `count` task numbers of `leader`; the first is returned.
    pub(super) async fn take_numbers(&self, leader: InstanceId, count: u32) -> Result<u32, String> {
        self.store
            .call(move |store| store.take_team_numbers(leader, count))
            .await
            .map_err(|error| {
                tracing::warn!(%leader, code = %error.code, "could not number new tasks");
                "Claude Manager could not number the new tasks".to_owned()
            })
    }

    /// The task's first history entry.
    pub(super) async fn record_created(&self, job: &TeamJob, by: TeamSpeaker) {
        self.record_created_by(job, by, None).await;
    }

    /// The task's first history entry, naming the 監工 account that handed it out.
    pub(in crate::team) async fn record_created_by(
        &self,
        job: &TeamJob,
        by: TeamSpeaker,
        lead: Option<cm_proto::TeamMemberName>,
    ) {
        self.add_history(
            &job.id,
            TeamHistoryEntry::Created(TeamCreated {
                by,
                lead,
                priority: job.priority,
                at: job.created_at,
            }),
        )
        .await;
    }
}

/// What a worker gets first: the task, how it will be judged, and anything that waited for
/// it (feedback, or what an earlier worker left).
pub(super) fn first_message(order: &Order, pending: Option<String>) -> String {
    let mut text = order.spec.clone().unwrap_or_default();
    if let Some(criteria) = &order.criteria {
        text.push_str("\n\n## Acceptance criteria\n\n");
        text.push_str(criteria);
    }
    if let Some(pending) = pending.filter(|pending| !pending.trim().is_empty()) {
        text.push_str("\n\n");
        text.push_str(&pending);
    }
    text
}

/// `T-0012`.
pub(super) fn label(number: u32) -> String {
    format!("T-{number:04}")
}

pub(super) fn priority_name(priority: TeamPriority) -> &'static str {
    match priority {
        TeamPriority::Urgent => "urgent",
        TeamPriority::High => "high",
        TeamPriority::Normal => "normal",
        TeamPriority::Low => "low",
    }
}

pub(super) fn parse_priority(name: &str) -> TeamPriority {
    [TeamPriority::Urgent, TeamPriority::High, TeamPriority::Low]
        .into_iter()
        .find(|priority| priority_name(*priority) == name)
        .unwrap_or_default()
}

/// Stored eligibility; anyone when it cannot be read.
pub(super) fn parse_eligibility(text: &str) -> TeamEligibility {
    serde_json::from_str(text).unwrap_or_default()
}

pub(super) fn stored_eligibility(eligibility: &TeamEligibility) -> String {
    serde_json::to_string(eligibility).unwrap_or_else(|_| "{}".to_owned())
}

pub(super) fn parse_dependencies(text: &str) -> Vec<String> {
    serde_json::from_str(text).unwrap_or_default()
}

pub(super) fn stored_dependencies(dependencies: &[String]) -> String {
    serde_json::to_string(dependencies).unwrap_or_else(|_| "[]".to_owned())
}

/// Waits for the scheduler: never started, or sent back.
pub(super) fn is_waiting(state: TeamJobState) -> bool {
    matches!(state, TeamJobState::Queued | TeamJobState::ChangesRequested)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_as_people_write_them() {
        assert_eq!(label(7), "T-0007");
        assert_eq!(label(12_345), "T-12345");
    }

    #[test]
    fn stored_names_come_back() {
        for priority in [
            TeamPriority::Urgent,
            TeamPriority::High,
            TeamPriority::Normal,
            TeamPriority::Low,
        ] {
            assert_eq!(parse_priority(priority_name(priority)), priority);
        }
        assert_eq!(parse_priority("weird"), TeamPriority::Normal);
        assert!(parse_eligibility("not json").is_anyone());
        let dependencies = vec!["t0001".to_owned()];
        assert_eq!(
            parse_dependencies(&stored_dependencies(&dependencies)),
            dependencies
        );
    }
}
