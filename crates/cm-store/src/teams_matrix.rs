//! Automatic dispatch, phase 3 (`docs/team-dispatch.md`〈驗收矩陣〉): each goal's acceptance
//! matrix (checks of its project's list, per platform) and the latest result of each cell of its
//! final acceptance. Changing the cells clears the results, which were of the old matrix.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::error::StoreError;

/// One cell: a check id on a platform (`linux`, `mac`, `windows`).
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TeamMatrixCellRecord {
    pub platform: String,
    pub check: String,
}

/// The latest run of one cell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamMatrixResultRecord {
    pub platform: String,
    pub check: String,
    /// A `TeamCheckOutcome` wire name.
    pub outcome: String,
    pub exit_code: Option<i32>,
    /// At most 2 KiB.
    pub output: String,
    pub commit: String,
    pub started_at: Timestamp,
    pub ended_at: Timestamp,
}

/// One goal's matrix and its latest results, each in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamGoalMatrixRecord {
    pub team: String,
    pub goal: String,
    pub cells: Vec<TeamMatrixCellRecord>,
    /// `user` or `leader`; `None` without cells.
    pub set_by: Option<String>,
    pub updated_at: Option<Timestamp>,
    pub results: Vec<TeamMatrixResultRecord>,
}

const RESULT_COLUMNS: &str = "platform, check_id, outcome, exit_code, output, checked_commit, \
    started_at, ended_at";

impl Store {
    /// The goals of `team` with a matrix or results, oldest goal first.
    pub fn team_goal_matrices(&self, team: &str) -> Result<Vec<TeamGoalMatrixRecord>, StoreError> {
        crate::teams::require_team(&self.conn, team)?;
        let goals: Vec<String> = {
            let mut statement = self.conn.prepare(
                "SELECT id FROM team_goals WHERE team_id = ?1 AND (\
                 EXISTS(SELECT 1 FROM team_goal_matrix WHERE goal_id = team_goals.id) OR \
                 EXISTS(SELECT 1 FROM team_matrix_results WHERE goal_id = team_goals.id)) \
                 ORDER BY created_at, id",
            )?;
            statement
                .query_map([team], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        let mut matrices = Vec::with_capacity(goals.len());
        for goal in goals {
            matrices.push(read_matrix(&self.conn, team, &goal)?);
        }
        Ok(matrices)
    }

    /// One goal's matrix and results; `None` when the goal has neither, or is not there.
    pub fn team_goal_matrix(&self, goal: &str) -> Result<Option<TeamGoalMatrixRecord>, StoreError> {
        let Some(team) = goal_team(&self.conn, goal)? else {
            return Ok(None);
        };
        let matrix = read_matrix(&self.conn, &team, goal)?;
        Ok((!matrix.cells.is_empty() || !matrix.results.is_empty()).then_some(matrix))
    }

    /// Replaces a goal's cells (none removes the matrix) and clears its results; nothing
    /// changes, and false comes back, when the cells are the same in the same order. The goal
    /// must exist; at most 16 cells, each once.
    pub fn set_team_goal_matrix(
        &mut self,
        goal: &str,
        cells: &[TeamMatrixCellRecord],
        set_by: &str,
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let cells: Vec<(TeamMatrixCellRecord, &str)> =
            cells.iter().map(|cell| (cell.clone(), set_by)).collect();
        self.set_team_goal_matrix_cells(goal, &cells, at)
    }

    /// Who set each of a goal's cells (`user` or `leader`), in the cells' order; none without a
    /// matrix. 監工 may only add to the cells the person set (`docs/team-dispatch.md`〈誰能設、
    /// 限制〉).
    pub fn team_goal_matrix_setters(
        &self,
        goal: &str,
    ) -> Result<Vec<(TeamMatrixCellRecord, String)>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT platform, check_id, set_by FROM team_goal_matrix WHERE goal_id = ?1 \
             ORDER BY position",
        )?;
        let cells = statement
            .query_map([goal], |row| {
                Ok((
                    TeamMatrixCellRecord {
                        platform: row.get("platform")?,
                        check: row.get("check_id")?,
                    },
                    row.get("set_by")?,
                ))
            })?
            .collect::<Result<_, _>>()?;
        Ok(cells)
    }

    /// [`Store::set_team_goal_matrix`] with who set each cell: the same cells in the same order
    /// change nothing, whoever is named.
    pub fn set_team_goal_matrix_cells(
        &mut self,
        goal: &str,
        cells: &[(TeamMatrixCellRecord, &str)],
        at: Timestamp,
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        if goal_team(&tx, goal)?.is_none() {
            return Err(StoreError::NotFound {
                what: "goal",
                id: goal.to_owned(),
            });
        }
        let kept = read_cells(&tx, goal)?;
        if kept.len() == cells.len() && kept.iter().zip(cells).all(|(kept, (cell, _))| kept == cell)
        {
            return Ok(false);
        }
        tx.execute("DELETE FROM team_goal_matrix WHERE goal_id = ?1", [goal])?;
        tx.execute("DELETE FROM team_matrix_results WHERE goal_id = ?1", [goal])?;
        for (position, (cell, set_by)) in cells.iter().enumerate() {
            tx.execute(
                "INSERT INTO team_goal_matrix (goal_id, platform, check_id, position, set_by, \
                 updated_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    goal,
                    cell.platform,
                    cell.check,
                    i64::try_from(position).unwrap_or(i64::MAX),
                    set_by,
                    millis(at)
                ],
            )?;
        }
        tx.commit()?;
        Ok(true)
    }

    /// Replaces a goal's results with one final acceptance's, in the order it ran.
    pub fn save_team_matrix_results(
        &mut self,
        goal: &str,
        results: &[TeamMatrixResultRecord],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        if goal_team(&tx, goal)?.is_none() {
            return Err(StoreError::NotFound {
                what: "goal",
                id: goal.to_owned(),
            });
        }
        tx.execute("DELETE FROM team_matrix_results WHERE goal_id = ?1", [goal])?;
        for (position, result) in results.iter().enumerate() {
            tx.execute(
                &format!(
                    "INSERT INTO team_matrix_results (goal_id, position, {RESULT_COLUMNS}) \
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)"
                ),
                params![
                    goal,
                    i64::try_from(position).unwrap_or(i64::MAX),
                    result.platform,
                    result.check,
                    result.outcome,
                    result.exit_code,
                    result.output,
                    result.commit,
                    millis(result.started_at),
                    millis(result.ended_at),
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }
}

fn goal_team(conn: &rusqlite::Connection, goal: &str) -> Result<Option<String>, StoreError> {
    Ok(conn
        .query_row(
            "SELECT team_id FROM team_goals WHERE id = ?1",
            [goal],
            |row| row.get(0),
        )
        .optional()?)
}

fn read_cells(
    conn: &rusqlite::Connection,
    goal: &str,
) -> Result<Vec<TeamMatrixCellRecord>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT platform, check_id FROM team_goal_matrix WHERE goal_id = ?1 ORDER BY position",
    )?;
    let cells = statement
        .query_map([goal], |row| {
            Ok(TeamMatrixCellRecord {
                platform: row.get("platform")?,
                check: row.get("check_id")?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(cells)
}

fn read_matrix(
    conn: &rusqlite::Connection,
    team: &str,
    goal: &str,
) -> Result<TeamGoalMatrixRecord, StoreError> {
    let cells = read_cells(conn, goal)?;
    // Who set it last: 監工 when any cell is its own (the person setting cells sets them all).
    let (set_by, updated_at) = conn
        .query_row(
            "SELECT set_by, updated_at FROM team_goal_matrix WHERE goal_id = ?1 \
             ORDER BY set_by = 'leader' DESC, position LIMIT 1",
            [goal],
            |row| {
                Ok((
                    row.get::<_, String>("set_by")?,
                    timestamp(row, "updated_at")?,
                ))
            },
        )
        .optional()?
        .unzip();
    let mut statement = conn.prepare(&format!(
        "SELECT {RESULT_COLUMNS} FROM team_matrix_results WHERE goal_id = ?1 ORDER BY position"
    ))?;
    let results = statement
        .query_map([goal], result_from_row)?
        .collect::<Result<_, _>>()?;
    Ok(TeamGoalMatrixRecord {
        team: team.to_owned(),
        goal: goal.to_owned(),
        cells,
        set_by,
        updated_at,
        results,
    })
}

fn result_from_row(row: &Row<'_>) -> rusqlite::Result<TeamMatrixResultRecord> {
    Ok(TeamMatrixResultRecord {
        platform: row.get("platform")?,
        check: row.get("check_id")?,
        outcome: row.get("outcome")?,
        exit_code: row.get("exit_code")?,
        output: row.get("output")?,
        commit: row.get("checked_commit")?,
        started_at: timestamp(row, "started_at")?,
        ended_at: timestamp(row, "ended_at")?,
    })
}

#[cfg(test)]
#[path = "teams_matrix_tests.rs"]
mod tests;
