//! Automatic checks and how often the main account is woken: each main account's review
//! policy, its projects' check commands, and the tasks marked high-risk
//! (old teams, `docs/data-model.md`〈舊協作的資料表〉).

use cm_model::InstanceId;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::error::StoreError;

/// How often a main account is woken; the defaults until it is changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TeamReviewPolicyRecord {
    pub check_rounds: u32,
    pub digest_minutes: u32,
    pub digest_tasks: u32,
}

impl Default for TeamReviewPolicyRecord {
    fn default() -> Self {
        Self {
            check_rounds: 3,
            digest_minutes: 30,
            digest_tasks: 5,
        }
    }
}

/// One project of one main account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamProjectRecord {
    pub leader: InstanceId,
    /// The repository folder, a path on this computer.
    pub folder: String,
    pub check_command: Option<String>,
    pub check_timeout_minutes: u32,
}

impl Store {
    /// The main account's projects with settings, by folder.
    pub fn team_projects(&self, leader: InstanceId) -> Result<Vec<TeamProjectRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT folder, check_command, check_timeout_minutes FROM team_projects \
             WHERE leader_id = ?1 ORDER BY folder",
        )?;
        let projects = statement
            .query_map([leader.to_string()], |row| {
                Ok(TeamProjectRecord {
                    leader,
                    folder: row.get(0)?,
                    check_command: row.get(1)?,
                    check_timeout_minutes: row.get(2)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(projects)
    }

    pub fn team_project(
        &self,
        leader: InstanceId,
        folder: &str,
    ) -> Result<Option<TeamProjectRecord>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT check_command, check_timeout_minutes FROM team_projects \
                 WHERE leader_id = ?1 AND folder = ?2",
                params![leader.to_string(), folder],
                |row| {
                    Ok(TeamProjectRecord {
                        leader,
                        folder: folder.to_owned(),
                        check_command: row.get(0)?,
                        check_timeout_minutes: row.get(1)?,
                    })
                },
            )
            .optional()?)
    }

    /// The tasks marked high-risk that still exist (`low` and `medium` are not); marks of
    /// tasks gone are dropped.
    pub fn team_high_risk_jobs(&mut self) -> Result<Vec<String>, StoreError> {
        self.conn.execute(
            "DELETE FROM team_job_risks WHERE job_id NOT IN (SELECT id FROM team_jobs)",
            [],
        )?;
        let mut statement = self
            .conn
            .prepare("SELECT job_id FROM team_job_risks WHERE risk = 'high' ORDER BY job_id")?;
        let jobs = statement
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(jobs)
    }
}
