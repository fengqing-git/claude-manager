//! Automatic dispatch, phase 3 (`docs/team-dispatch.md`〈成績〉): each worker's record per model
//! class and kind of work, in whole numbers. Counts are thousandths ([`OUTCOME_UNIT`]) so that
//! age can weigh them down: every whole day since `decayed_at` multiplies them by 2^(−1/30), by
//! a table of millionths, and what is left of a day carries over to the next time.

use cm_model::InstanceId;
use jiff::{SignedDuration, Timestamp};
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::convert::{millis, parsed_optional, timestamp};
use crate::error::StoreError;
use crate::teams::TeamWorkerRecord;

/// One task (or round) in a record's counts.
pub const OUTCOME_UNIT: i64 = 1000;
/// A record not added to for this long is dropped.
pub const OUTCOMES_KEPT: SignedDuration = SignedDuration::from_hours(180 * 24);

const DAY_MILLIS: i64 = 24 * 60 * 60 * 1000;
/// Days in which an outcome comes to weigh half.
const HALF_LIFE_DAYS: i64 = 30;
/// 2^(−d/30) in millionths for d in 0..30, rounded.
const DECAY: [i64; 30] = [
    1_000_000, 977_160, 954_842, 933_033, 911_722, 890_899, 870_551, 850_667, 831_238, 812_252,
    793_701, 775_572, 757_858, 740_549, 723_635, 707_107, 690_956, 675_175, 659_754, 644_685,
    629_961, 615_572, 601_513, 587_774, 574_349, 561_231, 548_412, 535_887, 523_647, 511_687,
];

/// `value` after `days` whole days: × 2^(−(days mod 30)/30) by the table, rounded half up, then
/// halved once for every 30 days (rounding down).
pub fn decay(value: i64, days: i64) -> i64 {
    if days <= 0 || value <= 0 {
        return value.max(0);
    }
    let halvings = days / HALF_LIFE_DAYS;
    if halvings >= 63 {
        return 0;
    }
    let factor = DECAY[usize::try_from(days % HALF_LIFE_DAYS).unwrap_or(0)];
    let scaled = (i128::from(value) * i128::from(factor) + 500_000) / 1_000_000;
    i64::try_from(scaled).unwrap_or(i64::MAX) >> halvings
}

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

impl TeamOutcomeRecord {
    /// The record as it weighs at `now`: decayed by the whole days since `decayed_at`.
    pub fn decayed_to(&self, now: Timestamp) -> Self {
        let days = (millis(now) - millis(self.decayed_at)).max(0) / DAY_MILLIS;
        if days == 0 {
            return self.clone();
        }
        let decayed_at = self
            .decayed_at
            .checked_add(SignedDuration::from_millis(days.saturating_mul(DAY_MILLIS)))
            .unwrap_or(now);
        Self {
            tasks: decay(self.tasks, days),
            accepted: decay(self.accepted, days),
            first_pass: decay(self.first_pass, days),
            rounds: decay(self.rounds, days),
            seconds: decay(self.seconds, days),
            decayed_at,
            ..self.clone()
        }
    }
}

/// One finished task's outcome for the member it counts for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamOutcomeDelta {
    pub worker: TeamWorkerRecord,
    pub class: String,
    pub kind: String,
    pub is_accepted: bool,
    /// Accepted at the first review: no send-back and no failed check in its turn.
    pub is_first_pass: bool,
    /// Rounds in its turn: 1 plus the send-backs.
    pub rounds: u32,
    /// Its runs' time, for an accepted task.
    pub seconds: u64,
    pub at: Timestamp,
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

    /// Adds one outcome to its record, decayed to `delta.at` first, and drops every record not
    /// added to within [`OUTCOMES_KEPT`]. False when the worker is gone (nothing is kept).
    pub fn add_team_outcome(&mut self, delta: &TeamOutcomeDelta) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        let (account, agent) = match &delta.worker {
            TeamWorkerRecord::Account(id) => (Some(id.to_string()), None),
            TeamWorkerRecord::Agent(id) => (None, Some(id.clone())),
        };
        if !worker_exists(&tx, account.as_deref(), agent.as_deref())? {
            return Ok(false);
        }
        let stored = tx
            .query_row(
                &format!(
                    "SELECT {COLUMNS} FROM team_outcomes WHERE (instance_id = ?1 OR agent_id = ?2) \
                     AND class = ?3 AND kind = ?4"
                ),
                params![account, agent, delta.class, delta.kind],
                outcome_from_row,
            )
            .optional()?;
        let mut record = match stored {
            Some(stored) => stored.decayed_to(delta.at),
            None => TeamOutcomeRecord {
                worker: delta.worker.clone(),
                class: delta.class.clone(),
                kind: delta.kind.clone(),
                tasks: 0,
                accepted: 0,
                first_pass: 0,
                rounds: 0,
                seconds: 0,
                count: 0,
                decayed_at: delta.at,
                updated_at: delta.at,
            },
        };
        record.tasks = record.tasks.saturating_add(OUTCOME_UNIT);
        if delta.is_accepted {
            record.accepted = record.accepted.saturating_add(OUTCOME_UNIT);
            record.seconds = record
                .seconds
                .saturating_add(i64::try_from(delta.seconds).unwrap_or(i64::MAX));
        }
        if delta.is_first_pass {
            record.first_pass = record.first_pass.saturating_add(OUTCOME_UNIT);
        }
        record.rounds = record
            .rounds
            .saturating_add(i64::from(delta.rounds.max(1)).saturating_mul(OUTCOME_UNIT));
        record.count = record.count.saturating_add(1);
        record.updated_at = delta.at;
        tx.execute(
            "DELETE FROM team_outcomes WHERE (instance_id = ?1 OR agent_id = ?2) \
             AND class = ?3 AND kind = ?4",
            params![account, agent, delta.class, delta.kind],
        )?;
        tx.execute(
            &format!(
                "INSERT INTO team_outcomes ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, \
                 ?10, ?11, ?12)"
            ),
            params![
                account,
                agent,
                record.class,
                record.kind,
                record.tasks,
                record.accepted,
                record.first_pass,
                record.rounds,
                record.seconds,
                record.count,
                millis(record.decayed_at),
                millis(record.updated_at),
            ],
        )?;
        let oldest = delta
            .at
            .checked_sub(OUTCOMES_KEPT)
            .unwrap_or(Timestamp::MIN);
        tx.execute(
            "DELETE FROM team_outcomes WHERE updated_at < ?1",
            [millis(oldest)],
        )?;
        tx.commit()?;
        Ok(true)
    }
}

fn worker_exists(
    tx: &Transaction<'_>,
    account: Option<&str>,
    agent: Option<&str>,
) -> Result<bool, StoreError> {
    let exists = match (account, agent) {
        (Some(id), _) => tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM instances WHERE id = ?1)",
            [id],
            |row| row.get(0),
        )?,
        (None, Some(id)) => tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM host_agents WHERE id = ?1)",
            [id],
            |row| row.get(0),
        )?,
        (None, None) => false,
    };
    Ok(exists)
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

#[cfg(test)]
#[path = "teams_outcomes_tests.rs"]
mod tests;
