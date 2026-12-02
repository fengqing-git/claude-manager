//! Automatic dispatch, phase 3 (old teams, `docs/data-model.md`〈舊協作的資料表〉): each worker's record per model
//! class and kind of work, in whole numbers. Counts are thousandths ([`OUTCOME_UNIT`]) so that
//! age can weigh them down: every whole day since `decayed_at` multiplies them by 2^(−1/30), by
//! a table of millionths, and what is left of a day carries over to the next time.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::Row;

use crate::Store;
use crate::convert::{parsed_optional, timestamp};
use crate::error::StoreError;
use crate::teams::TeamWorkerRecord;

/// One worker's record for one model class and kind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamOutcomeRecord {
    pub worker: TeamWorkerRecord,
    /// A `ProfileClass` wire name.
    pub class: String,
    /// A `WorkKind` wire name.
    pub kind: String,
    /// Tasks, accepted ones, ones accepted at the first review, and rounds, in thousandths,
    /// decayed up to `decayed_at`.
    pub tasks: i64,
    pub accepted: i64,
    pub first_pass: i64,
    pub rounds: i64,
    /// Run time of the accepted tasks, decayed up to `decayed_at`.
    pub seconds: i64,
    /// Outcomes recorded, never decayed.
    pub count: u32,
    /// The counts are as of this moment: it moves on by whole days only.
    pub decayed_at: Timestamp,
    pub updated_at: Timestamp,
}

const COLUMNS: &str = "instance_id, agent_id, class, kind, tasks, accepted, first_pass, rounds, \
    seconds, count, decayed_at, updated_at";

impl Store {
    /// Every record, accounts first, by worker, class and kind, as stored (not decayed to now).
    pub fn team_outcomes(&self) -> Result<Vec<TeamOutcomeRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM team_outcomes \
             ORDER BY instance_id IS NULL, instance_id, agent_id, class, kind"
        ))?;
        let rows = statement
            .query_map([], outcome_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }
}

fn outcome_from_row(row: &Row<'_>) -> rusqlite::Result<TeamOutcomeRecord> {
    let account = parsed_optional(row, "instance_id", str::parse::<InstanceId>)?;
    let agent: Option<String> = row.get("agent_id")?;
    let worker = match (account, agent) {
        (Some(id), _) => TeamWorkerRecord::Account(id),
        (None, Some(id)) => TeamWorkerRecord::Agent(id),
        // The schema keeps exactly one of them.
        (None, None) => TeamWorkerRecord::Agent(String::new()),
    };
    Ok(TeamOutcomeRecord {
        worker,
        class: row.get("class")?,
        kind: row.get("kind")?,
        tasks: row.get("tasks")?,
        accepted: row.get("accepted")?,
        first_pass: row.get("first_pass")?,
        rounds: row.get("rounds")?,
        seconds: row.get("seconds")?,
        count: row.get("count")?,
        decayed_at: timestamp(row, "decayed_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}
