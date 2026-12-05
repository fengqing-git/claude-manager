//! What waits for the person without blocking anyone (`docs/crew.md`). Bodies are JSON the
//! daemon writes and reads.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, optional_timestamp, timestamp};
use crate::error::StoreError;

/// Settled asks kept per goal.
const KEPT_ASKS: u32 = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrewAskRecord {
    pub id: String,
    pub goal: String,
    pub task: Option<String>,
    /// `question`, `report` or `command`.
    pub kind: String,
    pub body: String,
    /// `open`, `answered` or `dismissed`.
    pub state: String,
    pub answer: Option<String>,
    /// `user` or `lead`.
    pub answered_by: Option<String>,
    pub created_at: Timestamp,
    pub answered_at: Option<Timestamp>,
}

const COLUMNS: &str = "id, goal_id, task_id, kind, body, state, answer, answered_by, created_at, \
    answered_at";

impl Store {
    /// Adds an ask, and lets go of the goal's oldest settled ones.
    pub fn add_crew_ask(&mut self, ask: &CrewAskRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            &format!(
                "INSERT INTO crew_asks ({COLUMNS}) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
            ),
            params![
                ask.id,
                ask.goal,
                ask.task,
                ask.kind,
                ask.body,
                ask.state,
                ask.answer,
                ask.answered_by,
                millis(ask.created_at),
                ask.answered_at.map(millis),
            ],
        )?;
        tx.execute(
            "DELETE FROM crew_asks WHERE goal_id = ?1 AND state <> 'open' AND id NOT IN \
             (SELECT id FROM crew_asks WHERE goal_id = ?1 AND state <> 'open' \
             ORDER BY created_at DESC, id LIMIT ?2)",
            params![ask.goal, KEPT_ASKS],
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn crew_ask(&self, id: &str) -> Result<Option<CrewAskRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM crew_asks WHERE id = ?1"),
                [id],
                ask_from_row,
            )
            .optional()?)
    }

    /// Every open ask, oldest first.
    pub fn open_crew_asks(&self) -> Result<Vec<CrewAskRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_asks WHERE state = 'open' ORDER BY created_at, id"
        ))?;
        let asks = statement
            .query_map([], ask_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(asks)
    }

    /// The goal's asks, newest first.
    pub fn crew_goal_asks(&self, goal: &str, limit: u32) -> Result<Vec<CrewAskRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM crew_asks WHERE goal_id = ?1 \
             ORDER BY created_at DESC, id LIMIT ?2"
        ))?;
        let asks = statement
            .query_map(params![goal, limit], ask_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(asks)
    }

    /// Answers or dismisses an open ask; whether it was open.
    pub fn settle_crew_ask(
        &mut self,
        id: &str,
        state: &str,
        answer: Option<&str>,
        by: Option<&str>,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE crew_asks SET state = ?2, answer = ?3, answered_by = ?4, answered_at = ?5 \
             WHERE id = ?1 AND state = 'open'",
            params![id, state, answer, by, millis(at)],
        )?;
        Ok(changed > 0)
    }
}

fn ask_from_row(row: &Row<'_>) -> rusqlite::Result<CrewAskRecord> {
    Ok(CrewAskRecord {
        id: row.get("id")?,
        goal: row.get("goal_id")?,
        task: row.get("task_id")?,
        kind: row.get("kind")?,
        body: row.get("body")?,
        state: row.get("state")?,
        answer: row.get("answer")?,
        answered_by: row.get("answered_by")?,
        created_at: timestamp(row, "created_at")?,
        answered_at: optional_timestamp(row, "answered_at")?,
    })
}
