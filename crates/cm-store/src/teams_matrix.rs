//! Automatic dispatch, phase 3 (old teams, `docs/data-model.md`〈舊協作的資料表〉): each goal's acceptance
//! matrix (checks of its project's list, per platform) and the latest result of each cell of its
//! final acceptance. Changing the cells clears the results, which were of the old matrix.

use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row};

use crate::Store;
use crate::convert::timestamp;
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
    // Who set it last: 駕駛員 when any cell is its own (the person setting cells sets them all).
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
