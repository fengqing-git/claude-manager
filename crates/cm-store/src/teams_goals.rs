//! A team's goals: each one a 監工 main conversation (`docs/role-teams.md`〈監工主對話〉).

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, parsed_optional, timestamp};
use crate::error::StoreError;
use crate::teams::require_team;

/// One goal as stored; who runs it and how it waits are the daemon's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamGoalRecord {
    pub id: String,
    pub team: String,
    pub title: String,
    pub folder: String,
    /// The Claude Code conversation, once it started.
    pub session: Option<String>,
    /// The 監工 member that runs it now, or last did.
    pub lead: Option<InstanceId>,
    /// `starting`, `running`, `idle` or `waiting_lead`.
    pub state: String,
    pub is_archived: bool,
    /// The latest `TeamLeadChange` entries as a JSON array, at most 20.
    pub lead_changes: String,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

const COLUMNS: &str = "id, team_id, title, folder, session, lead_instance, state, is_archived, \
    lead_changes, created_at, updated_at";

impl Store {
    /// A team's goals, newest first.
    pub fn team_goals(&self, team: &str) -> Result<Vec<TeamGoalRecord>, StoreError> {
        require_team(&self.conn, team)?;
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM team_goals WHERE team_id = ?1 ORDER BY created_at DESC, id"
        ))?;
        let goals = statement
            .query_map([team], goal_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(goals)
    }

    /// Every team's goals, newest first: what the daemon takes up when it starts.
    pub fn all_team_goals(&self) -> Result<Vec<TeamGoalRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {COLUMNS} FROM team_goals ORDER BY created_at DESC, id"
        ))?;
        let goals = statement
            .query_map([], goal_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(goals)
    }

    pub fn team_goal(&self, id: &str) -> Result<Option<TeamGoalRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                &format!("SELECT {COLUMNS} FROM team_goals WHERE id = ?1"),
                [id],
                goal_from_row,
            )
            .optional()?)
    }

    /// Adds or replaces a goal; its team must exist.
    pub fn save_team_goal(&mut self, goal: &TeamGoalRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_team(&tx, &goal.team)?;
        tx.execute(
            &format!(
                "INSERT INTO team_goals ({COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, \
                 ?10, ?11) ON CONFLICT(id) DO UPDATE SET team_id = excluded.team_id, \
                 title = excluded.title, folder = excluded.folder, session = excluded.session, \
                 lead_instance = excluded.lead_instance, state = excluded.state, \
                 is_archived = excluded.is_archived, lead_changes = excluded.lead_changes, \
                 updated_at = excluded.updated_at"
            ),
            params![
                goal.id,
                goal.team,
                goal.title,
                goal.folder,
                goal.session,
                goal.lead.map(|id| id.to_string()),
                goal.state,
                goal.is_archived,
                goal.lead_changes,
                millis(goal.created_at),
                millis(goal.updated_at),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }
}

fn goal_from_row(row: &Row<'_>) -> rusqlite::Result<TeamGoalRecord> {
    Ok(TeamGoalRecord {
        id: row.get("id")?,
        team: row.get("team_id")?,
        title: row.get("title")?,
        folder: row.get("folder")?,
        session: row.get("session")?,
        lead: parsed_optional(row, "lead_instance", str::parse::<InstanceId>)?,
        state: row.get("state")?,
        is_archived: row.get("is_archived")?,
        lead_changes: row.get("lead_changes")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}
