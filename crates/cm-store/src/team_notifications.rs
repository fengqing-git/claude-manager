//! What a main account's conversation should hear of the tasks it handed out, until the app
//! delivers it: finished, failed, paused or cancelled (only the latest of these per task), and
//! the helper's messages and what the user told the helper (each kept).

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{Row, params};

use crate::Store;
use crate::convert::{millis, parsed, timestamp};
use crate::error::StoreError;

/// What a notification says about its task.
pub const NOTIFICATION_KINDS: [&str; 7] = [
    "finished",
    "failed",
    "paused",
    "cancelled",
    "message",
    "user_message",
    "integration",
];

/// Kinds that are not the task's state (words someone wrote, news of its goal's integration
/// branch): each is kept.
const MESSAGE_KINDS: [&str; 3] = ["message", "user_message", "integration"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TeamNotificationRecord {
    pub id: i64,
    pub job: String,
    pub leader: InstanceId,
    /// One of [`NOTIFICATION_KINDS`].
    pub kind: String,
    pub text: String,
    pub created_at: Timestamp,
}

impl Store {
    /// Keeps a notification and returns its id. A task's state (anything but a message)
    /// replaces the one still waiting; beyond `keep` in all, the oldest go.
    pub fn add_team_notification(
        &mut self,
        job: &str,
        leader: InstanceId,
        kind: &str,
        text: &str,
        created_at: Timestamp,
        keep: usize,
    ) -> Result<i64, StoreError> {
        let tx = self.conn.transaction()?;
        if !MESSAGE_KINDS.contains(&kind) {
            tx.execute(
                "DELETE FROM team_notifications WHERE job_id = ?1 \
                 AND kind NOT IN ('message', 'user_message', 'integration')",
                [job],
            )?;
        }
        tx.execute(
            "INSERT INTO team_notifications (job_id, leader_id, kind, text, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![job, leader.to_string(), kind, text, millis(created_at)],
        )?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "DELETE FROM team_notifications WHERE id NOT IN \
             (SELECT id FROM team_notifications ORDER BY id DESC LIMIT ?1)",
            [i64::try_from(keep).unwrap_or(i64::MAX)],
        )?;
        tx.commit()?;
        Ok(id)
    }

    /// Every notification waiting, oldest first.
    pub fn list_team_notifications(&self) -> Result<Vec<TeamNotificationRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, job_id, leader_id, kind, text, created_at FROM team_notifications \
             ORDER BY id",
        )?;
        let notifications = statement
            .query_map([], notification_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(notifications)
    }

    /// Removes delivered or dismissed notifications; how many there were.
    pub fn delete_team_notifications(&mut self, ids: &[i64]) -> Result<usize, StoreError> {
        let tx = self.conn.transaction()?;
        let mut removed = 0;
        for id in ids {
            removed += tx.execute("DELETE FROM team_notifications WHERE id = ?1", [id])?;
        }
        tx.commit()?;
        Ok(removed)
    }

    /// Removes a task's waiting state (not the messages nor integration news): its main
    /// account learned it another way.
    pub fn delete_team_state_notifications(&mut self, job: &str) -> Result<usize, StoreError> {
        Ok(self.conn.execute(
            "DELETE FROM team_notifications WHERE job_id = ?1 \
             AND kind NOT IN ('message', 'user_message', 'integration')",
            [job],
        )?)
    }
}

fn notification_from_row(row: &Row<'_>) -> rusqlite::Result<TeamNotificationRecord> {
    Ok(TeamNotificationRecord {
        id: row.get("id")?,
        job: row.get("job_id")?,
        leader: parsed(row, "leader_id", str::parse::<InstanceId>)?,
        kind: row.get("kind")?,
        text: row.get("text")?,
        created_at: timestamp(row, "created_at")?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::NewInstanceRecord;

    fn account(store: &mut Store) -> InstanceId {
        let id = InstanceId::generate();
        store
            .create_instance(NewInstanceRecord {
                id,
                name: cm_model::InstanceName::parse("Main").unwrap(),
                color: None,
                proxy_id: None,
                environment: cm_model::Environment {
                    timezone: cm_model::Timezone::utc(),
                    locale: cm_model::Locale::parse("en_US.UTF-8").unwrap(),
                },
                resources: cm_model::Resources::DEFAULT,
                hardware: cm_model::HardwareProfile::default(),
                share_sessions: false,
                sync_host_sessions: false,
                claude_version: None,
                created_at: Timestamp::UNIX_EPOCH,
            })
            .unwrap();
        id
    }

    fn kinds(store: &Store) -> Vec<(String, String)> {
        store
            .list_team_notifications()
            .unwrap()
            .into_iter()
            .map(|record| (record.job, record.kind))
            .collect()
    }

    #[test]
    fn a_task_keeps_its_latest_state_and_every_message() {
        let mut store = Store::open_in_memory().unwrap();
        let main = account(&mut store);
        let now = Timestamp::UNIX_EPOCH;
        store
            .add_team_notification("t1", main, "message", "hi", now, 50)
            .unwrap();
        store
            .add_team_notification("t1", main, "paused", "", now, 50)
            .unwrap();
        store
            .add_team_notification("t2", main, "failed", "x", now, 50)
            .unwrap();
        store
            .add_team_notification("t1", main, "message", "again", now, 50)
            .unwrap();
        store
            .add_team_notification("t1", main, "finished", "done", now, 50)
            .unwrap();
        assert_eq!(
            kinds(&store),
            [
                ("t1".to_owned(), "message".to_owned()),
                ("t2".to_owned(), "failed".to_owned()),
                ("t1".to_owned(), "message".to_owned()),
                ("t1".to_owned(), "finished".to_owned()),
            ]
        );
        assert_eq!(store.delete_team_state_notifications("t1").unwrap(), 1);
        let ids: Vec<i64> = store
            .list_team_notifications()
            .unwrap()
            .iter()
            .map(|record| record.id)
            .collect();
        assert_eq!(store.delete_team_notifications(&ids[..2]).unwrap(), 2);
        assert_eq!(kinds(&store), [("t1".to_owned(), "message".to_owned())]);
    }

    #[test]
    fn only_the_newest_are_kept_and_deleting_a_task_takes_its_own() {
        let mut store = Store::open_in_memory().unwrap();
        let main = account(&mut store);
        for n in 0..5 {
            store
                .add_team_notification(
                    &format!("t{n}"),
                    main,
                    "message",
                    "m",
                    Timestamp::UNIX_EPOCH,
                    3,
                )
                .unwrap();
        }
        let jobs: Vec<String> = kinds(&store).into_iter().map(|(job, _)| job).collect();
        assert_eq!(jobs, ["t2", "t3", "t4"]);
        assert!(!store.delete_team_job("t3").unwrap(), "no such task row");
        let jobs: Vec<String> = kinds(&store).into_iter().map(|(job, _)| job).collect();
        assert_eq!(jobs, ["t2", "t4"]);
        assert!(
            store
                .add_team_notification("t9", main, "unknown", "m", Timestamp::UNIX_EPOCH, 3)
                .is_err()
        );
    }
}
