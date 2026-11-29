//! Work orders: each main account's factory switch and task numbers, and every task's history
//! (`docs/delegation.md`〈工單〉).

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::error::StoreError;
use crate::team::{MAX_TEAM_HISTORY, TeamHistoryRecord, require_account};

/// What a history entry may be.
pub const HISTORY_KINDS: [&str; 12] = [
    "created",
    "attempt",
    "review",
    "reassigned",
    "question",
    "answer",
    "check",
    "retry",
    "cancelled",
    "cross_review",
    "escalated",
    "merge",
];

impl Store {
    /// Turns the account's factory on or off; the account must exist. Its other settings stay.
    pub fn set_team_factory(
        &mut self,
        instance: InstanceId,
        running: bool,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_account(&tx, instance)?;
        tx.execute(
            "INSERT INTO team_settings (instance_id, enabled, factory_running) VALUES (?1, 0, ?2) \
             ON CONFLICT(instance_id) DO UPDATE SET factory_running = excluded.factory_running",
            params![instance.to_string(), running],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Reserves `count` task numbers of `leader` and returns the first. Numbers never repeat,
    /// even for tasks deleted since.
    pub fn take_team_numbers(&mut self, leader: InstanceId, count: u32) -> Result<u32, StoreError> {
        let tx = self.conn.transaction()?;
        require_account(&tx, leader)?;
        let saved: Option<u32> = tx
            .query_row(
                "SELECT next_number FROM team_settings WHERE instance_id = ?1",
                [leader.to_string()],
                |row| row.get(0),
            )
            .optional()?;
        let highest: Option<u32> = tx.query_row(
            "SELECT MAX(number) FROM team_jobs WHERE leader_id = ?1",
            [leader.to_string()],
            |row| row.get(0),
        )?;
        let first = saved
            .unwrap_or(1)
            .max(highest.map_or(1, |highest| highest.saturating_add(1)));
        let next = first.saturating_add(count);
        tx.execute(
            "INSERT INTO team_settings (instance_id, enabled, next_number) VALUES (?1, 0, ?2) \
             ON CONFLICT(instance_id) DO UPDATE SET next_number = excluded.next_number",
            params![leader.to_string(), next],
        )?;
        tx.commit()?;
        Ok(first)
    }

    /// Appends an entry to a task's history; past [`MAX_TEAM_HISTORY`] the oldest go. `kind`
    /// must be one of [`HISTORY_KINDS`]: the schema refuses others.
    pub fn add_team_history(
        &mut self,
        job: &str,
        kind: &str,
        body: &str,
        at: Timestamp,
    ) -> Result<i64, StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "INSERT INTO team_job_history (job_id, kind, body, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![job, kind, body, millis(at)],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "DELETE FROM team_job_history WHERE job_id = ?1 AND id NOT IN \
             (SELECT id FROM team_job_history WHERE job_id = ?1 ORDER BY id DESC LIMIT ?2)",
            params![job, i64::try_from(MAX_TEAM_HISTORY).unwrap_or(i64::MAX)],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// A task's history, oldest first.
    pub fn team_history(&self, job: &str) -> Result<Vec<TeamHistoryRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, job_id, kind, body, created_at FROM team_job_history \
             WHERE job_id = ?1 ORDER BY id",
        )?;
        let entries = statement
            .query_map([job], |row| {
                Ok(TeamHistoryRecord {
                    id: row.get("id")?,
                    job: row.get("job_id")?,
                    kind: row.get("kind")?,
                    body: row.get("body")?,
                    created_at: timestamp(row, "created_at")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(entries)
    }

    /// The history entries of `kind` of `team`'s tasks written at or after `since`, oldest
    /// first: the runs (`attempt`) that ended today, for the team's daily run hours
    /// (`docs/team-dispatch.md`〈預算〉).
    pub fn team_history_since(
        &self,
        team: &str,
        kind: &str,
        since: Timestamp,
    ) -> Result<Vec<TeamHistoryRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT h.id, h.job_id, h.kind, h.body, h.created_at FROM team_job_history h \
             JOIN team_jobs j ON j.id = h.job_id \
             WHERE j.team_id = ?1 AND h.kind = ?2 AND h.created_at >= ?3 ORDER BY h.id",
        )?;
        let entries = statement
            .query_map(params![team, kind, millis(since)], |row| {
                Ok(TeamHistoryRecord {
                    id: row.get("id")?,
                    job: row.get("job_id")?,
                    kind: row.get("kind")?,
                    body: row.get("body")?,
                    created_at: timestamp(row, "created_at")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(entries)
    }

    /// How many tasks of `goal` there are that 監工 or the person handed out: tasks Claude
    /// Manager made itself (`created` by `check`) do not count against `goalMaxTasks`.
    pub fn team_goal_task_count(&self, goal: &str) -> Result<u32, StoreError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM team_jobs j WHERE j.goal_id = ?1 AND NOT EXISTS (\
             SELECT 1 FROM team_job_history h WHERE h.job_id = j.id AND h.kind = 'created' \
             AND json_extract(h.body, '$.by') = 'check')",
            [goal],
            |row| row.get(0),
        )?)
    }
}

#[cfg(test)]
#[path = "team_orders_tests.rs"]
mod tests;
