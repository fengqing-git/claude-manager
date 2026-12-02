//! Automatic dispatch in role-based teams (old teams, `docs/data-model.md`〈舊協作的資料表〉): the person's own worker
//! profiles, agents' recent usage limits, what each task said about its work and where it
//! went, the suggestion cards and the risk of each task. Bodies are JSON the daemon writes and
//! checks; the store only keeps them.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, parsed_optional, timestamp};
use crate::error::StoreError;
use crate::teams::{TeamWorkerRecord, require_team};

/// The person's own profile of a worker; `None` keeps the default.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamWorkerProfileRecord {
    pub worker: TeamWorkerRecord,
    /// `WorkKind` names.
    pub strengths: Option<Vec<String>>,
    /// `low`, `medium` or `high`.
    pub cost: Option<String>,
    pub updated_at: Timestamp,
}

/// What a task said about its work and where it went (`TeamWork`, `TeamPlacement` as JSON).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamJobDispatchRecord {
    pub job: String,
    pub work: Option<String>,
    pub placement: Option<String>,
    pub updated_at: Timestamp,
}

/// A suggestion card (`TeamSuggestion` as JSON in `body`; `state` and `decided_at` win over
/// what the body says).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamSuggestionRecord {
    pub id: String,
    pub team: String,
    pub goal: Option<String>,
    pub body: String,
    /// `open`, `applied`, `dismissed` or `obsolete`.
    pub state: String,
    pub created_at: Timestamp,
    pub decided_at: Option<Timestamp>,
}

impl Store {
    /// The person's own profiles, accounts first, each in the order it was set.
    pub fn team_worker_profiles(&self) -> Result<Vec<TeamWorkerProfileRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT instance_id, agent_id, strengths, cost, updated_at FROM team_worker_profiles \
             ORDER BY instance_id IS NULL, updated_at, instance_id, agent_id",
        )?;
        let profiles = statement
            .query_map([], profile_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(profiles)
    }

    pub fn team_job_dispatch(
        &self,
        job: &str,
    ) -> Result<Option<TeamJobDispatchRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT job_id, work, placement, updated_at FROM team_job_dispatch \
                 WHERE job_id = ?1",
                [job],
                dispatch_from_row,
            )
            .optional()?)
    }

    /// The rows of every task that still exists; rows of tasks gone are dropped.
    pub fn team_job_dispatches(&mut self) -> Result<Vec<TeamJobDispatchRecord>, StoreError> {
        self.conn.execute(
            "DELETE FROM team_job_dispatch WHERE job_id NOT IN (SELECT id FROM team_jobs)",
            [],
        )?;
        let mut statement = self.conn.prepare(
            "SELECT job_id, work, placement, updated_at FROM team_job_dispatch ORDER BY job_id",
        )?;
        let rows = statement
            .query_map([], dispatch_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// The team's open suggestions and those decided since `decided_since`, oldest first.
    pub fn team_suggestions(
        &self,
        team: &str,
        decided_since: Timestamp,
    ) -> Result<Vec<TeamSuggestionRecord>, StoreError> {
        require_team(&self.conn, team)?;
        let mut statement = self.conn.prepare(
            "SELECT id, team_id, goal_id, body, state, created_at, decided_at \
             FROM team_suggestions WHERE team_id = ?1 AND (state = 'open' OR decided_at >= ?2) \
             ORDER BY created_at, id",
        )?;
        let rows = statement
            .query_map(params![team, millis(decided_since)], suggestion_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Every stated risk (`low`, `medium`, `high`) of tasks that still exist, by task; marks
    /// of tasks gone are dropped.
    pub fn team_job_risk_levels(&mut self) -> Result<Vec<(String, String)>, StoreError> {
        self.conn.execute(
            "DELETE FROM team_job_risks WHERE job_id NOT IN (SELECT id FROM team_jobs)",
            [],
        )?;
        let mut statement = self
            .conn
            .prepare("SELECT job_id, risk FROM team_job_risks ORDER BY job_id")?;
        let risks = statement
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<_, _>>()?;
        Ok(risks)
    }
}

fn profile_from_row(row: &Row<'_>) -> rusqlite::Result<TeamWorkerProfileRecord> {
    let account = parsed_optional(row, "instance_id", str::parse::<InstanceId>)?;
    let agent: Option<String> = row.get("agent_id")?;
    let worker = match (account, agent) {
        (Some(id), _) => TeamWorkerRecord::Account(id),
        (None, Some(id)) => TeamWorkerRecord::Agent(id),
        // The schema keeps exactly one of them.
        (None, None) => TeamWorkerRecord::Agent(String::new()),
    };
    let strengths: Option<String> = row.get("strengths")?;
    Ok(TeamWorkerProfileRecord {
        worker,
        // Written by this store from a list of words; anything else reads as the default.
        strengths: strengths.and_then(|kinds| serde_json::from_str(&kinds).ok()),
        cost: row.get("cost")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

fn dispatch_from_row(row: &Row<'_>) -> rusqlite::Result<TeamJobDispatchRecord> {
    Ok(TeamJobDispatchRecord {
        job: row.get("job_id")?,
        work: row.get("work")?,
        placement: row.get("placement")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

fn suggestion_from_row(row: &Row<'_>) -> rusqlite::Result<TeamSuggestionRecord> {
    Ok(TeamSuggestionRecord {
        id: row.get("id")?,
        team: row.get("team_id")?,
        goal: row.get("goal_id")?,
        body: row.get("body")?,
        state: row.get("state")?,
        created_at: timestamp(row, "created_at")?,
        decided_at: optional_timestamp(row, "decided_at")?,
    })
}

#[cfg(test)]
#[path = "teams_dispatch_tests.rs"]
mod tests;
