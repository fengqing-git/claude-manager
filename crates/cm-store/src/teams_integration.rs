//! Automatic dispatch, phase 2 (old teams, `docs/data-model.md`〈舊協作的資料表〉): each goal's integration
//! branch and its merge queue, each project's list of checks, and what a team task carries of
//! its cross review, escalation and integration. Bodies are JSON the daemon writes and checks;
//! the store only keeps them.

use std::collections::BTreeMap;

use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::error::StoreError;
use crate::teams::require_team;

/// The id the old check command of a project has in its list.
pub const DEFAULT_CHECK_DEF: &str = "default";

/// One goal's integration branch in one repository (`TeamIntegration` without its items).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamIntegrationRecord {
    pub team: String,
    pub goal: String,
    /// The repository folder, a path on this computer.
    pub repository: String,
    /// `cm/goal/<goal>`; the schema refuses anything else.
    pub branch: String,
    pub base: String,
    pub head: Option<String>,
    pub work_branch: Option<String>,
    pub synced: Option<String>,
    pub worktree: Option<String>,
    /// A `TeamIntegrationState` wire name.
    pub state: String,
    /// A `TeamIntegrationProblem` wire name.
    pub problem: Option<String>,
    pub note: Option<String>,
    /// `TeamIntegrationCheck` as JSON.
    pub last_check: Option<String>,
    pub final_rounds: u32,
    /// `TeamLanding` as JSON.
    pub landed: Option<String>,
    pub created_at: Timestamp,
    pub updated_at: Timestamp,
}

/// One accepted task in its goal's merge queue.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamMergeItemRecord {
    pub job: String,
    pub goal: String,
    pub repository: String,
    /// A `TeamMergeState` wire name.
    pub state: String,
    /// The task's accepted commit.
    pub commit: String,
    pub queued_at: Timestamp,
    pub at: Timestamp,
    pub conflict_files: Vec<String>,
    pub integration_job: Option<String>,
    pub rounds: u32,
    pub merge_commit: Option<String>,
    pub note: Option<String>,
}

/// One check of a project's list (`TeamCheckDef`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamCheckDefRecord {
    pub id: String,
    pub name: Option<String>,
    pub command: String,
    pub timeout_minutes: u32,
    /// `linux`, `mac` or `windows`.
    pub platform: Option<String>,
    pub on_task: bool,
    pub on_merge: bool,
    pub on_final: bool,
}

/// What a team task carries of phase 2 besides its merge, each as JSON
/// (`TeamReviewLink`, `TeamReviewTarget`, `TeamEscalation`, `TeamIntegrates`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamJobLinksRecord {
    pub job: String,
    pub review: Option<String>,
    pub reviews: Option<String>,
    pub escalation: Option<String>,
    pub integrates: Option<String>,
    pub updated_at: Timestamp,
}

impl TeamJobLinksRecord {}

const INTEGRATION_COLUMNS: &str = "team_id, goal_id, repository, branch, base, head, work_branch, \
    synced, worktree, state, problem, note, last_check, final_rounds, landed, created_at, \
    updated_at";

const ITEM_COLUMNS: &str = "job_id, goal_id, repository, state, task_commit, queued_at, at, \
    conflict_files, integration_job, rounds, merge_commit, note";

const DEF_COLUMNS: &str =
    "id, name, command, timeout_minutes, platform, on_task, on_merge, on_final";

impl Store {
    /// The team's integration branches, oldest first.
    pub fn team_integrations(&self, team: &str) -> Result<Vec<TeamIntegrationRecord>, StoreError> {
        require_team(&self.conn, team)?;
        let mut statement = self.conn.prepare(&format!(
            "SELECT {INTEGRATION_COLUMNS} FROM team_integrations WHERE team_id = ?1 \
             ORDER BY created_at, goal_id, repository"
        ))?;
        let rows = statement
            .query_map([team], integration_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Every integration branch of every team, for the daemon to take up again as it starts.
    pub fn all_team_integrations(&self) -> Result<Vec<TeamIntegrationRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {INTEGRATION_COLUMNS} FROM team_integrations \
             ORDER BY team_id, created_at, goal_id, repository"
        ))?;
        let rows = statement
            .query_map([], integration_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Adds an integration branch or replaces what one says (its team and creation time stay);
    /// the goal must be one of `record.team`'s.
    pub fn save_team_integration(
        &mut self,
        record: &TeamIntegrationRecord,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        let owner: Option<String> = tx
            .query_row(
                "SELECT team_id FROM team_goals WHERE id = ?1",
                [&record.goal],
                |row| row.get(0),
            )
            .optional()?;
        if owner.as_deref() != Some(record.team.as_str()) {
            return Err(StoreError::NotFound {
                what: "goal",
                id: record.goal.clone(),
            });
        }
        tx.execute(
            &format!(
                "INSERT INTO team_integrations ({INTEGRATION_COLUMNS}) VALUES (?1, ?2, ?3, ?4, \
                 ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17) \
                 ON CONFLICT(goal_id, repository) DO UPDATE SET branch = excluded.branch, \
                 base = excluded.base, head = excluded.head, work_branch = excluded.work_branch, \
                 synced = excluded.synced, worktree = excluded.worktree, state = excluded.state, \
                 problem = excluded.problem, note = excluded.note, \
                 last_check = excluded.last_check, final_rounds = excluded.final_rounds, \
                 landed = excluded.landed, updated_at = excluded.updated_at"
            ),
            params![
                record.team,
                record.goal,
                record.repository,
                record.branch,
                record.base,
                record.head,
                record.work_branch,
                record.synced,
                record.worktree,
                record.state,
                record.problem,
                record.note,
                record.last_check,
                record.final_rounds,
                record.landed,
                millis(record.created_at),
                millis(record.updated_at),
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Every merge item of tasks that still exist, by integration branch and order; rows of
    /// tasks gone are dropped.
    pub fn all_team_merge_items(&mut self) -> Result<Vec<TeamMergeItemRecord>, StoreError> {
        self.conn.execute(
            "DELETE FROM team_merge_queue WHERE job_id NOT IN (SELECT id FROM team_jobs)",
            [],
        )?;
        let mut statement = self.conn.prepare(&format!(
            "SELECT {ITEM_COLUMNS} FROM team_merge_queue \
             ORDER BY goal_id, repository, queued_at, job_id"
        ))?;
        let rows = statement
            .query_map([], item_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Adds or replaces a task's merge item; its integration branch must exist.
    pub fn save_team_merge_item(&mut self, record: &TeamMergeItemRecord) -> Result<(), StoreError> {
        let files = if record.conflict_files.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&record.conflict_files).map_err(StoreError::Encode)?)
        };
        self.conn.execute(
            &format!(
                "INSERT INTO team_merge_queue ({ITEM_COLUMNS}) VALUES (?1, ?2, ?3, ?4, ?5, ?6, \
                 ?7, ?8, ?9, ?10, ?11, ?12) ON CONFLICT(job_id) DO UPDATE SET \
                 goal_id = excluded.goal_id, repository = excluded.repository, \
                 state = excluded.state, task_commit = excluded.task_commit, \
                 queued_at = excluded.queued_at, at = excluded.at, \
                 conflict_files = excluded.conflict_files, \
                 integration_job = excluded.integration_job, rounds = excluded.rounds, \
                 merge_commit = excluded.merge_commit, note = excluded.note"
            ),
            params![
                record.job,
                record.goal,
                record.repository,
                record.state,
                record.commit,
                millis(record.queued_at),
                millis(record.at),
                files,
                record.integration_job,
                record.rounds,
                record.merge_commit,
                record.note,
            ],
        )?;
        Ok(())
    }

    /// One project's checks, in order.
    pub fn team_check_defs(
        &self,
        team: &str,
        folder: &str,
    ) -> Result<Vec<TeamCheckDefRecord>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {DEF_COLUMNS} FROM team_check_defs WHERE team_id = ?1 AND folder = ?2 \
             ORDER BY position, id"
        ))?;
        let rows = statement
            .query_map(params![team, folder], def_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }

    /// Every project's checks of the team, by folder, each list in order.
    pub fn team_check_def_lists(
        &self,
        team: &str,
    ) -> Result<BTreeMap<String, Vec<TeamCheckDefRecord>>, StoreError> {
        require_team(&self.conn, team)?;
        let mut statement = self.conn.prepare(&format!(
            "SELECT folder, {DEF_COLUMNS} FROM team_check_defs WHERE team_id = ?1 \
             ORDER BY folder, position, id"
        ))?;
        let mut lists: BTreeMap<String, Vec<TeamCheckDefRecord>> = BTreeMap::new();
        let rows = statement.query_map([team], |row| {
            Ok((row.get::<_, String>("folder")?, def_from_row(row)?))
        })?;
        for row in rows {
            let (folder, def) = row?;
            lists.entry(folder).or_default().push(def);
        }
        Ok(lists)
    }

    pub fn team_job_links(&self, job: &str) -> Result<Option<TeamJobLinksRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT job_id, review, reviews, escalation, integrates, updated_at \
                 FROM team_job_links WHERE job_id = ?1",
                [job],
                links_from_row,
            )
            .optional()?)
    }

    /// The links of every task that still exists; rows of tasks gone are dropped.
    pub fn all_team_job_links(&mut self) -> Result<Vec<TeamJobLinksRecord>, StoreError> {
        self.conn.execute(
            "DELETE FROM team_job_links WHERE job_id NOT IN (SELECT id FROM team_jobs)",
            [],
        )?;
        let mut statement = self.conn.prepare(
            "SELECT job_id, review, reviews, escalation, integrates, updated_at \
             FROM team_job_links ORDER BY job_id",
        )?;
        let rows = statement
            .query_map([], links_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(rows)
    }
}

fn integration_from_row(row: &Row<'_>) -> rusqlite::Result<TeamIntegrationRecord> {
    Ok(TeamIntegrationRecord {
        team: row.get("team_id")?,
        goal: row.get("goal_id")?,
        repository: row.get("repository")?,
        branch: row.get("branch")?,
        base: row.get("base")?,
        head: row.get("head")?,
        work_branch: row.get("work_branch")?,
        synced: row.get("synced")?,
        worktree: row.get("worktree")?,
        state: row.get("state")?,
        problem: row.get("problem")?,
        note: row.get("note")?,
        last_check: row.get("last_check")?,
        final_rounds: row.get("final_rounds")?,
        landed: row.get("landed")?,
        created_at: timestamp(row, "created_at")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

fn item_from_row(row: &Row<'_>) -> rusqlite::Result<TeamMergeItemRecord> {
    let files: Option<String> = row.get("conflict_files")?;
    Ok(TeamMergeItemRecord {
        job: row.get("job_id")?,
        goal: row.get("goal_id")?,
        repository: row.get("repository")?,
        state: row.get("state")?,
        commit: row.get("task_commit")?,
        queued_at: timestamp(row, "queued_at")?,
        at: timestamp(row, "at")?,
        // Written by this store from a list of names; anything else reads as none.
        conflict_files: files
            .and_then(|files| serde_json::from_str(&files).ok())
            .unwrap_or_default(),
        integration_job: row.get("integration_job")?,
        rounds: row.get("rounds")?,
        merge_commit: row.get("merge_commit")?,
        note: row.get("note")?,
    })
}

fn def_from_row(row: &Row<'_>) -> rusqlite::Result<TeamCheckDefRecord> {
    Ok(TeamCheckDefRecord {
        id: row.get("id")?,
        name: row.get("name")?,
        command: row.get("command")?,
        timeout_minutes: row.get("timeout_minutes")?,
        platform: row.get("platform")?,
        on_task: row.get("on_task")?,
        on_merge: row.get("on_merge")?,
        on_final: row.get("on_final")?,
    })
}

fn links_from_row(row: &Row<'_>) -> rusqlite::Result<TeamJobLinksRecord> {
    Ok(TeamJobLinksRecord {
        job: row.get("job_id")?,
        review: row.get("review")?,
        reviews: row.get("reviews")?,
        escalation: row.get("escalation")?,
        integrates: row.get("integrates")?,
        updated_at: timestamp(row, "updated_at")?,
    })
}

#[cfg(test)]
#[path = "teams_integration_tests.rs"]
mod tests;
