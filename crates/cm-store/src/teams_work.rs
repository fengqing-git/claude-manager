//! Work in role-based teams: each task's handoff pack, each team's activity feed, and the
//! members the person paused (old teams, `docs/data-model.md`〈舊協作的資料表〉). Bodies are JSON the daemon writes.

use jiff::Timestamp;
use rusqlite::params;

use crate::Store;
use crate::convert::millis;
use crate::error::StoreError;
use crate::teams::TeamWorkerRecord;

/// A task's handoff pack (`TeamHandoff` as JSON).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamHandoffRecord {
    pub job: String,
    pub body: String,
    pub revision: u32,
    pub updated_at: Timestamp,
}

/// One line of a team's activity feed (`TeamActivity` as JSON; its `seq` and `at` are the
/// record's).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamActivityRecord {
    pub team: String,
    pub seq: u64,
    pub at: Timestamp,
    pub body: String,
}

impl Store {
    /// The members the person paused, in every team, in the order they were paused.
    pub fn team_worker_holds(&self) -> Result<Vec<TeamWorkerRecord>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT worker FROM team_worker_holds ORDER BY held_at, worker")?;
        let keys: Vec<String> = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(keys
            .iter()
            .filter_map(|key| TeamWorkerRecord::from_key(key))
            .collect())
    }

    /// Pauses a member everywhere, or lets it work again; whether that changed anything.
    pub fn set_team_worker_hold(
        &mut self,
        worker: &TeamWorkerRecord,
        is_held: bool,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let changed = if is_held {
            self.conn.execute(
                "INSERT OR IGNORE INTO team_worker_holds (worker, held_at) VALUES (?1, ?2)",
                params![worker.key(), millis(at)],
            )?
        } else {
            self.conn.execute(
                "DELETE FROM team_worker_holds WHERE worker = ?1",
                [worker.key()],
            )?
        };
        Ok(changed > 0)
    }
}
