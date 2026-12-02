//! The pause of all 協作 work of before the crew.

use jiff::Timestamp;
use rusqlite::OptionalExtension;

use crate::Store;
use crate::convert::timestamp;
use crate::error::StoreError;

/// All 協作 work is paused: since when, and the tasks that pause paused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamPauseRecord {
    pub since: Timestamp,
    pub held: Vec<String>,
}

impl Store {
    /// Whether all 協作 work is paused, and what that pause holds.
    pub fn team_pause(&self) -> Result<Option<TeamPauseRecord>, StoreError> {
        let since: Option<Timestamp> = self
            .conn
            .query_row("SELECT since FROM team_pause WHERE id = 1", [], |row| {
                timestamp(row, "since")
            })
            .optional()?;
        let Some(since) = since else {
            return Ok(None);
        };
        let mut statement = self
            .conn
            .prepare("SELECT job_id FROM team_pause_held ORDER BY job_id")?;
        let held = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(Some(TeamPauseRecord { since, held }))
    }
}

#[cfg(test)]
#[path = "teams_lineups_tests.rs"]
mod tests;
