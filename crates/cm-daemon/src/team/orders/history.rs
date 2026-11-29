//! Every round of a task, appended and never changed (`team_job_history`): it was created,
//! each run, each review, each reassignment. `team.history` and the `history` tool read it.

use cm_proto::{TeamHistoryEntry, TeamJobHistory};
use jiff::Timestamp;

use super::super::Team;

impl Team {
    /// Appends an entry; a failure is logged, the task goes on.
    pub(in crate::team) async fn add_history(&self, job: &str, entry: TeamHistoryEntry) {
        let kind = kind_name(&entry);
        let Ok(body) = serde_json::to_string(&entry) else {
            return;
        };
        let id = job.to_owned();
        let added = self
            .store
            .call(move |store| store.add_team_history(&id, kind, &body, Timestamp::now()))
            .await;
        if let Err(error) = added {
            tracing::warn!(job, code = %error.code, "could not keep a task's history");
        }
    }

    /// The task's entries, oldest first; an error when they could not be read, for whatever
    /// counts on them (`retry.rs`) rather than taking none for an answer.
    pub(in crate::team) async fn history_entries(
        &self,
        id: &str,
    ) -> Result<Vec<TeamHistoryEntry>, String> {
        let job = id.to_owned();
        let records = self
            .store
            .call(move |store| store.team_history(&job))
            .await
            .map_err(|error| error.message)?;
        Ok(records
            .into_iter()
            .filter_map(|record| serde_json::from_str(&record.body).ok())
            .collect())
    }

    /// The task's history, oldest first; `None` for a task the daemon does not have.
    pub(in crate::team) async fn history(&self, id: &str) -> Option<TeamJobHistory> {
        let (number, task, criteria) = {
            let board = self.board();
            let entry = board.get(id)?;
            (
                entry.job.number,
                entry.order.spec.clone().unwrap_or_default(),
                entry.order.criteria.clone(),
            )
        };
        let job = id.to_owned();
        let records = self
            .store
            .call(move |store| store.team_history(&job))
            .await
            .unwrap_or_default();
        let entries = records
            .into_iter()
            .filter_map(|record| serde_json::from_str(&record.body).ok())
            .collect();
        Some(TeamJobHistory {
            job: id.to_owned(),
            number,
            task,
            criteria,
            entries,
        })
    }
}

fn kind_name(entry: &TeamHistoryEntry) -> &'static str {
    match entry {
        TeamHistoryEntry::Created(_) => "created",
        TeamHistoryEntry::Attempt(_) => "attempt",
        TeamHistoryEntry::Review(_) => "review",
        TeamHistoryEntry::Reassigned(_) => "reassigned",
        TeamHistoryEntry::Question { .. } => "question",
        TeamHistoryEntry::Answer(_) => "answer",
        TeamHistoryEntry::Check(_) => "check",
        TeamHistoryEntry::Retry(_) => "retry",
        TeamHistoryEntry::Cancelled(_) => "cancelled",
        TeamHistoryEntry::CrossReview(_) => "cross_review",
        TeamHistoryEntry::Escalated(_) => "escalated",
        TeamHistoryEntry::Merge(_) => "merge",
    }
}
