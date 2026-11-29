//! Work in role-based teams: each task's handoff pack, each team's activity feed, and the
//! members the person paused (`docs/role-teams.md`). Bodies are JSON the daemon writes.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::error::StoreError;
use crate::teams::{MAX_TEAM_ACTIVITY, TeamWorkerRecord, require_team};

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
    pub fn team_handoff(&self, job: &str) -> Result<Option<TeamHandoffRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT body, revision, updated_at FROM team_handoffs WHERE job_id = ?1",
                [job],
                |row| {
                    Ok(TeamHandoffRecord {
                        job: job.to_owned(),
                        body: row.get("body")?,
                        revision: row.get("revision")?,
                        updated_at: timestamp(row, "updated_at")?,
                    })
                },
            )
            .optional()?)
    }

    /// Adds or replaces a pack; it goes when its task is deleted.
    pub fn save_team_handoff(&mut self, handoff: &TeamHandoffRecord) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO team_handoffs (job_id, body, revision, updated_at) \
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT(job_id) DO UPDATE SET body = excluded.body, \
             revision = excluded.revision, updated_at = excluded.updated_at",
            params![
                handoff.job,
                handoff.body,
                handoff.revision,
                millis(handoff.updated_at)
            ],
        )?;
        Ok(())
    }

    /// Appends lines to a team's feed, numbering them after the last; past
    /// [`MAX_TEAM_ACTIVITY`] the oldest go. Returns them with their numbers, oldest first.
    pub fn append_team_activity(
        &mut self,
        team: &str,
        entries: &[(Timestamp, String)],
    ) -> Result<Vec<TeamActivityRecord>, StoreError> {
        let tx = self.conn.transaction()?;
        require_team(&tx, team)?;
        let last: Option<i64> = tx.query_row(
            "SELECT MAX(seq) FROM team_activity WHERE team_id = ?1",
            [team],
            |row| row.get(0),
        )?;
        let mut seq = u64::try_from(last.unwrap_or(0)).unwrap_or(0);
        let mut added = Vec::with_capacity(entries.len());
        for (at, body) in entries {
            let at = &crate::convert::to_millis(*at);
            seq += 1;
            tx.execute(
                "INSERT INTO team_activity (team_id, seq, at, body) VALUES (?1, ?2, ?3, ?4)",
                params![
                    team,
                    i64::try_from(seq).unwrap_or(i64::MAX),
                    millis(*at),
                    body
                ],
            )?;
            added.push(TeamActivityRecord {
                team: team.to_owned(),
                seq,
                at: *at,
                body: body.clone(),
            });
        }
        tx.execute(
            "DELETE FROM team_activity WHERE team_id = ?1 AND seq <= ?2",
            params![
                team,
                i64::try_from(seq.saturating_sub(MAX_TEAM_ACTIVITY as u64)).unwrap_or(0)
            ],
        )?;
        tx.commit()?;
        Ok(added)
    }

    /// The newest `limit` lines before `before` (all when `None`), oldest first, and whether
    /// earlier ones are left.
    pub fn team_activity(
        &self,
        team: &str,
        before: Option<u64>,
        limit: u32,
    ) -> Result<(Vec<TeamActivityRecord>, bool), StoreError> {
        require_team(&self.conn, team)?;
        let before = before.map_or(i64::MAX, |before| i64::try_from(before).unwrap_or(i64::MAX));
        let mut statement = self.conn.prepare(
            "SELECT seq, at, body FROM team_activity WHERE team_id = ?1 AND seq < ?2 \
             ORDER BY seq DESC LIMIT ?3",
        )?;
        let mut entries: Vec<TeamActivityRecord> = statement
            .query_map(params![team, before, i64::from(limit) + 1], |row| {
                let seq: i64 = row.get("seq")?;
                Ok(TeamActivityRecord {
                    team: team.to_owned(),
                    seq: u64::try_from(seq).unwrap_or(0),
                    at: timestamp(row, "at")?,
                    body: row.get("body")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let has_earlier = entries.len() > limit as usize;
        entries.truncate(limit as usize);
        entries.reverse();
        Ok((entries, has_earlier))
    }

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
