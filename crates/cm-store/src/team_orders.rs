//! Work orders: each main account's factory switch and task numbers, and every task's history
//! (old teams, `docs/data-model.md`〈舊協作的資料表〉).

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::convert::millis;
use crate::error::StoreError;
use crate::team::{MAX_TEAM_HISTORY, require_account};

impl Store {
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
}

#[cfg(test)]
#[path = "team_orders_tests.rs"]
mod tests;
