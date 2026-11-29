//! Automatic dispatch in role-based teams (`docs/team-dispatch.md`): the person's own worker
//! profiles, agents' recent usage limits, what each task said about its work and where it
//! went, the suggestion cards and the risk of each task. Bodies are JSON the daemon writes and
//! checks; the store only keeps them.

use cm_model::InstanceId;
use jiff::{SignedDuration, Timestamp};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, parsed_optional, timestamp};
use crate::error::StoreError;
use crate::teams::{TeamWorkerRecord, require_team};

/// How long an agent's usage limits are kept.
pub const AGENT_LIMITS_KEPT: SignedDuration = SignedDuration::from_hours(7 * 24);
/// Most usage limits kept for one agent; the oldest go first.
pub const MAX_AGENT_LIMITS: usize = 50;
/// Most suggestion cards one team keeps: decided ones go first, oldest first.
pub const MAX_STORED_SUGGESTIONS: usize = 200;
/// Tasks one query of [`Store::team_job_states`] names, well under SQLite's limit.
const JOBS_PER_QUERY: usize = 500;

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

/// A usage limit an agent's CLI reported.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentLimitRecord {
    pub agent: String,
    pub at: Timestamp,
    pub resets_at: Option<Timestamp>,
    /// `five_hour` or `weekly`, when the agent said.
    pub window: Option<String>,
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

    /// Keeps the person's profile of `profile.worker`, which must exist; with neither
    /// strengths nor cost it removes it.
    pub fn set_team_worker_profile(
        &mut self,
        profile: &TeamWorkerProfileRecord,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let (account, agent) = match &profile.worker {
            TeamWorkerRecord::Account(id) => {
                crate::team::require_account(&tx, *id)?;
                (Some(id.to_string()), None)
            }
            TeamWorkerRecord::Agent(id) => {
                crate::team::require_agent(&tx, id)?;
                (None, Some(id.as_str()))
            }
        };
        tx.execute(
            "DELETE FROM team_worker_profiles WHERE instance_id = ?1 OR agent_id = ?2",
            params![account, agent],
        )?;
        if profile.strengths.is_some() || profile.cost.is_some() {
            let strengths = profile
                .strengths
                .as_ref()
                .map(|kinds| serde_json::to_string(kinds).map_err(StoreError::Encode))
                .transpose()?;
            tx.execute(
                "INSERT INTO team_worker_profiles (instance_id, agent_id, strengths, cost, \
                 updated_at) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    account,
                    agent,
                    strengths,
                    profile.cost,
                    millis(profile.updated_at)
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Keeps a usage limit an agent reported (the same moment twice is kept once) and drops
    /// that agent's limits older than [`AGENT_LIMITS_KEPT`] or past [`MAX_AGENT_LIMITS`].
    pub fn record_agent_limit(&mut self, limit: &AgentLimitRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        crate::team::require_agent(&tx, &limit.agent)?;
        tx.execute(
            "INSERT OR IGNORE INTO team_agent_limits (agent_id, at, resets_at, quota_window) \
             VALUES (?1, ?2, ?3, ?4)",
            params![
                limit.agent,
                millis(limit.at),
                limit.resets_at.map(millis),
                limit.window
            ],
        )?;
        let oldest = millis(
            limit
                .at
                .checked_sub(AGENT_LIMITS_KEPT)
                .unwrap_or(Timestamp::MIN),
        );
        tx.execute(
            "DELETE FROM team_agent_limits WHERE agent_id = ?1 AND (at < ?2 OR at NOT IN \
             (SELECT at FROM team_agent_limits WHERE agent_id = ?1 ORDER BY at DESC LIMIT ?3))",
            params![limit.agent, oldest, MAX_AGENT_LIMITS as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every agent's usage limits since `since`, by agent, oldest first.
    pub fn agent_limits(&self, since: Timestamp) -> Result<Vec<AgentLimitRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT agent_id, at, resets_at, quota_window FROM team_agent_limits \
             WHERE at >= ?1 ORDER BY agent_id, at",
        )?;
        let limits = statement
            .query_map([millis(since)], |row| {
                Ok(AgentLimitRecord {
                    agent: row.get("agent_id")?,
                    at: timestamp(row, "at")?,
                    resets_at: optional_timestamp(row, "resets_at")?,
                    window: row.get("quota_window")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(limits)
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

    /// Adds or replaces a task's row; with neither work nor placement it removes it.
    pub fn save_team_job_dispatch(
        &mut self,
        record: &TeamJobDispatchRecord,
    ) -> Result<(), StoreError> {
        if record.work.is_none() && record.placement.is_none() {
            self.conn.execute(
                "DELETE FROM team_job_dispatch WHERE job_id = ?1",
                [&record.job],
            )?;
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO team_job_dispatch (job_id, work, placement, updated_at) \
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT(job_id) DO UPDATE SET work = excluded.work, \
             placement = excluded.placement, updated_at = excluded.updated_at",
            params![
                record.job,
                record.work,
                record.placement,
                millis(record.updated_at)
            ],
        )?;
        Ok(())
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

    pub fn team_suggestion(&self, id: &str) -> Result<Option<TeamSuggestionRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, team_id, goal_id, body, state, created_at, decided_at \
                 FROM team_suggestions WHERE id = ?1",
                [id],
                suggestion_from_row,
            )
            .optional()?)
    }

    /// Adds a suggestion, or replaces the body of one with its id (more tasks waiting on it);
    /// past [`MAX_STORED_SUGGESTIONS`] the team's oldest decided ones go, then its oldest.
    pub fn save_team_suggestion(
        &mut self,
        suggestion: &TeamSuggestionRecord,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_team(&tx, &suggestion.team)?;
        tx.execute(
            "INSERT INTO team_suggestions (id, team_id, goal_id, body, state, created_at, \
             decided_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7) ON CONFLICT(id) DO UPDATE SET \
             body = excluded.body",
            params![
                suggestion.id,
                suggestion.team,
                suggestion.goal,
                suggestion.body,
                suggestion.state,
                millis(suggestion.created_at),
                suggestion.decided_at.map(millis),
            ],
        )?;
        tx.execute(
            "DELETE FROM team_suggestions WHERE team_id = ?1 AND id NOT IN (SELECT id FROM \
             team_suggestions WHERE team_id = ?1 ORDER BY state = 'open' DESC, created_at DESC, \
             id DESC LIMIT ?2)",
            params![suggestion.team, MAX_STORED_SUGGESTIONS as i64],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Moves an open suggestion to `state` (`applied`, `dismissed` or `obsolete`) at `at`;
    /// `None`, and nothing changed, when it is not open (or not there).
    pub fn decide_team_suggestion(
        &mut self,
        id: &str,
        state: &str,
        at: Timestamp,
    ) -> Result<Option<TeamSuggestionRecord>, StoreError> {
        let changed = self.conn.execute(
            "UPDATE team_suggestions SET state = ?2, decided_at = ?3 \
             WHERE id = ?1 AND state = 'open'",
            params![id, state, millis(at)],
        )?;
        if changed == 0 {
            return Ok(None);
        }
        self.team_suggestion(id)
    }

    /// The state of each of `jobs` that still exists, by task; those gone are left out.
    pub fn team_job_states(&self, jobs: &[String]) -> Result<Vec<(String, String)>, StoreError> {
        let mut states = Vec::with_capacity(jobs.len());
        for chunk in jobs.chunks(JOBS_PER_QUERY) {
            let marks = vec!["?"; chunk.len()].join(", ");
            let mut statement = self.conn.prepare(&format!(
                "SELECT id, state FROM team_jobs WHERE id IN ({marks}) ORDER BY id"
            ))?;
            let found = statement
                .query_map(rusqlite::params_from_iter(chunk), |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })?
                .collect::<Result<Vec<(String, String)>, _>>()?;
            states.extend(found);
        }
        Ok(states)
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

    /// Keeps a task's stated risk; `None` (not stated) removes it.
    pub fn set_team_job_risk(&mut self, job: &str, risk: Option<&str>) -> Result<(), StoreError> {
        match risk {
            Some(risk) => self.conn.execute(
                "INSERT INTO team_job_risks (job_id, risk) VALUES (?1, ?2) \
                 ON CONFLICT(job_id) DO UPDATE SET risk = excluded.risk",
                params![job, risk],
            )?,
            None => self
                .conn
                .execute("DELETE FROM team_job_risks WHERE job_id = ?1", [job])?,
        };
        Ok(())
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
