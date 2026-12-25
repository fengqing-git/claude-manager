//! Which conversations are the crew's, so that no account's list shows them: each is kept in
//! `crew_meta` as it opens, whatever comes of it, until its project is deleted.

use std::collections::HashSet;

use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::error::StoreError;

/// Before a session in `crew_meta`; the value is the task it was opened for, or its goal, as
/// earlier versions kept it.
pub(crate) const SESSION: &str = "session:";
/// Since when each is kept as it opens.
const SINCE: &str = "sessions_since";

/// A conversation of a task that is closed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClosedCrewSession {
    pub session: String,
    pub task: String,
    pub closed_at: Timestamp,
}

/// Forgets what was opened for tasks of project `id`, before they go.
pub(crate) fn forget_sessions(conn: &Connection, id: &str) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM crew_meta WHERE substr(key, 1, length(?1)) = ?1 \
         AND value IN (SELECT id FROM crew_tasks WHERE project_id = ?2 \
         UNION SELECT id FROM crew_goals WHERE project_id = ?2)",
        [SESSION, id],
    )?;
    Ok(())
}

impl Store {
    /// `session` is opened for `task`.
    pub fn keep_crew_session(&mut self, session: &str, task: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO crew_meta (key, value) VALUES (?1 || lower(?2), ?3) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [SESSION, session, task],
        )?;
        Ok(())
    }

    /// Every conversation opened for a task that was closed after `after` and no later than
    /// `until`, the latest closed first, `limit` at most.
    pub fn closed_crew_sessions(
        &self,
        after: Timestamp,
        until: Timestamp,
        limit: u32,
    ) -> Result<Vec<ClosedCrewSession>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT substr(key, length(?1) + 1) AS opened, id, since \
             FROM crew_meta JOIN crew_tasks ON id = value \
             WHERE substr(key, 1, length(?1)) = ?1 AND state = 'closed' \
             AND since > ?2 AND since <= ?3 ORDER BY since DESC, opened LIMIT ?4",
        )?;
        let sessions = statement
            .query_map(
                params![SESSION, millis(after), millis(until), limit],
                |row| {
                    Ok(ClosedCrewSession {
                        session: row.get("opened")?,
                        task: row.get("id")?,
                        closed_at: timestamp(row, "since")?,
                    })
                },
            )?
            .collect::<Result<_, _>>()?;
        Ok(sessions)
    }

    /// The conversations accounts work on tasks in, closed ones too, and every one that was
    /// opened for any, whatever came of it.
    pub fn crew_sessions(&self) -> Result<Vec<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT session FROM crew_tasks WHERE session IS NOT NULL \
             AND worker LIKE 'account:%' \
             UNION SELECT substr(key, length(?1) + 1) FROM crew_meta \
             WHERE substr(key, 1, length(?1)) = ?1",
        )?;
        let sessions = statement
            .query_map([SESSION], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(sessions)
    }

    /// Whether `session` is a conversation the crew works in, whoever its worker is: this
    /// computer's own Claude Code too.
    pub fn is_crew_session(&self, session: &str) -> Result<bool, StoreError> {
        let is_crews = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM crew_tasks WHERE lower(session) = lower(?1)) \
             OR EXISTS (SELECT 1 FROM crew_meta WHERE key = ?2 || lower(?1))",
            [session, SESSION],
            |row| row.get(0),
        )?;
        Ok(is_crews)
    }

    /// Since when each conversation is kept as it opens: `now` the first time it is asked.
    pub fn crew_sessions_since(&mut self, now: Timestamp) -> Result<Timestamp, StoreError> {
        self.conn.execute(
            "INSERT INTO crew_meta (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO NOTHING",
            [SINCE, &now.as_millisecond().to_string()],
        )?;
        let kept: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM crew_meta WHERE key = ?1",
                [SINCE],
                |row| row.get(0),
            )
            .optional()?;
        let since = kept.and_then(|kept| kept.parse().ok());
        Ok(since
            .and_then(|since| Timestamp::from_millisecond(since).ok())
            .unwrap_or(now))
    }

    /// The ids of every task and goal, which the crew's worktrees are named after.
    pub fn crew_work_ids(&self) -> Result<HashSet<String>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id FROM crew_tasks UNION SELECT id FROM crew_goals")?;
        let ids = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(ids)
    }
}
