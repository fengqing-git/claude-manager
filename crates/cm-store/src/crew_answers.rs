//! What the phones' 協作 keeps across starts of the daemon: what a keyed request came to, a while,
//! so that one sent again gets its answer and nothing is done twice; and what each goal waits for
//! that they were told of. Only hashes and ids of the crew's own.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::error::StoreError;

/// Before a request's hash in `crew_meta`.
const PREFIX: &str = "phone_answer:";
const TOLD: &str = "phone_told_goals";
/// Digits of the time before a kept answer.
const AT_DIGITS: usize = 15;

/// Times in this spelling sort as they came.
fn stamp(at: Timestamp) -> String {
    format!("{:0AT_DIGITS$}", at.as_millisecond().max(0))
}

impl Store {
    /// Keeps `answer` of the request `key` names, and lets go of those from before `since`.
    pub fn keep_crew_answer(
        &mut self,
        key: &str,
        answer: &str,
        at: Timestamp,
        since: Timestamp,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        tx.execute(
            "DELETE FROM crew_meta WHERE substr(key, 1, length(?1)) = ?1 AND value < ?2",
            params![PREFIX, stamp(since)],
        )?;
        tx.execute(
            "INSERT INTO crew_meta (key, value) VALUES (?1 || ?2, ?3) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![PREFIX, key, format!("{}{answer}", stamp(at))],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// What was kept for `key` at `since` or later.
    pub fn crew_answer(&self, key: &str, since: Timestamp) -> Result<Option<String>, StoreError> {
        let kept: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM crew_meta WHERE key = ?1 || ?2 AND value >= ?3",
                params![PREFIX, key, stamp(since)],
                |row| row.get(0),
            )
            .optional()?;
        Ok(kept.and_then(|kept| kept.get(AT_DIGITS..).map(str::to_owned)))
    }

    /// Keeps what each goal waits for that phones were told of, as JSON the daemon writes.
    pub fn keep_crew_told(&mut self, told: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO crew_meta (key, value) VALUES (?1, ?2) \
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [TOLD, told],
        )?;
        Ok(())
    }

    pub fn crew_told(&self) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT value FROM crew_meta WHERE key = ?1",
                [TOLD],
                |row| row.get(0),
            )
            .optional()?)
    }
}
