//! Automatic checks and how often the main account is woken: each main account's review
//! policy, its projects' check commands, and the tasks marked high-risk
//! (`docs/delegation.md`〈自動驗收與喚醒〉).

use cm_model::InstanceId;
use rusqlite::{OptionalExtension, params};

use crate::Store;
use crate::error::StoreError;
use crate::team::require_account;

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
    pub fn team_review_policy(
        &self,
        instance: InstanceId,
    ) -> Result<TeamReviewPolicyRecord, StoreError> {
        let policy = self
            .conn
            .query_row(
                "SELECT check_rounds, digest_minutes, digest_tasks FROM team_settings \
                 WHERE instance_id = ?1",
                [instance.to_string()],
                |row| {
                    Ok(TeamReviewPolicyRecord {
                        check_rounds: row.get(0)?,
                        digest_minutes: row.get(1)?,
                        digest_tasks: row.get(2)?,
                    })
                },
            )
            .optional()?;
        Ok(policy.unwrap_or_default())
    }

    /// The account must exist; its other settings stay.
    pub fn set_team_review_policy(
        &mut self,
        instance: InstanceId,
        policy: &TeamReviewPolicyRecord,
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_account(&tx, instance)?;
        tx.execute(
            "INSERT INTO team_settings (instance_id, enabled, check_rounds, digest_minutes, \
             digest_tasks) VALUES (?1, 0, ?2, ?3, ?4) ON CONFLICT(instance_id) DO UPDATE SET \
             check_rounds = excluded.check_rounds, digest_minutes = excluded.digest_minutes, \
             digest_tasks = excluded.digest_tasks",
            params![
                instance.to_string(),
                policy.check_rounds,
                policy.digest_minutes,
                policy.digest_tasks
            ],
        )?;
        tx.commit()?;
        Ok(())
    }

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

    /// Keeps the project's settings; the main account must exist.
    pub fn set_team_project(&mut self, project: &TeamProjectRecord) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        require_account(&tx, project.leader)?;
        tx.execute(
            "INSERT INTO team_projects (leader_id, folder, check_command, check_timeout_minutes) \
             VALUES (?1, ?2, ?3, ?4) ON CONFLICT(leader_id, folder) DO UPDATE SET \
             check_command = excluded.check_command, \
             check_timeout_minutes = excluded.check_timeout_minutes",
            params![
                project.leader.to_string(),
                project.folder,
                project.check_command,
                project.check_timeout_minutes
            ],
        )?;
        tx.commit()?;
        Ok(())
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

    pub fn set_team_job_high_risk(&mut self, job: &str, is_high: bool) -> Result<(), StoreError> {
        if is_high {
            self.conn.execute(
                "INSERT OR IGNORE INTO team_job_risks (job_id, risk) VALUES (?1, 'high')",
                [job],
            )?;
        } else {
            self.conn
                .execute("DELETE FROM team_job_risks WHERE job_id = ?1", [job])?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use cm_model::{Environment, InstanceName, Locale, Resources, Timezone};
    use jiff::Timestamp;

    use super::*;
    use crate::NewInstanceRecord;

    fn account(store: &mut Store) -> InstanceId {
        let id = InstanceId::generate();
        store
            .create_instance(NewInstanceRecord {
                id,
                name: InstanceName::parse("Main").unwrap(),
                color: None,
                proxy_id: None,
                environment: Environment {
                    timezone: Timezone::utc(),
                    locale: Locale::parse("en_US.UTF-8").unwrap(),
                },
                resources: Resources::DEFAULT,
                hardware: crate::fixture_hardware(),
                share_sessions: false,
                sync_host_sessions: false,
                claude_version: None,
                created_at: Timestamp::UNIX_EPOCH,
            })
            .unwrap();
        id
    }

    #[test]
    fn a_review_policy_starts_at_the_defaults_and_keeps_what_is_set() {
        let mut store = Store::open_in_memory().unwrap();
        let main = account(&mut store);
        assert_eq!(
            store.team_review_policy(main).unwrap(),
            TeamReviewPolicyRecord::default()
        );
        let policy = TeamReviewPolicyRecord {
            check_rounds: 5,
            digest_minutes: 0,
            digest_tasks: 12,
        };
        store.set_team_review_policy(main, &policy).unwrap();
        assert_eq!(store.team_review_policy(main).unwrap(), policy);
        assert!(store.team_settings(main).unwrap().factory_running);
        let refused = TeamReviewPolicyRecord {
            check_rounds: 0,
            ..policy
        };
        assert!(store.set_team_review_policy(main, &refused).is_err());
        assert!(
            store
                .set_team_review_policy(InstanceId::generate(), &policy)
                .is_err()
        );
    }

    #[test]
    fn projects_keep_a_check_command_per_main_account_and_folder() {
        let mut store = Store::open_in_memory().unwrap();
        let main = account(&mut store);
        assert_eq!(store.team_project(main, "/repo").unwrap(), None);
        let project = TeamProjectRecord {
            leader: main,
            folder: "/repo".to_owned(),
            check_command: Some("just test".to_owned()),
            check_timeout_minutes: 15,
        };
        store.set_team_project(&project).unwrap();
        let changed = TeamProjectRecord {
            check_command: None,
            ..project.clone()
        };
        store.set_team_project(&changed).unwrap();
        assert_eq!(
            store.team_projects(main).unwrap(),
            std::slice::from_ref(&changed)
        );
        assert_eq!(store.team_project(main, "/repo").unwrap(), Some(changed));
    }

    #[test]
    fn high_risk_marks_of_tasks_that_are_gone_are_dropped() {
        let mut store = Store::open_in_memory().unwrap();
        store.set_team_job_high_risk("t1", true).unwrap();
        store.set_team_job_high_risk("t1", true).unwrap();
        assert!(
            store.team_high_risk_jobs().unwrap().is_empty(),
            "no such task"
        );
        store.set_team_job_high_risk("t2", false).unwrap();
    }
}
