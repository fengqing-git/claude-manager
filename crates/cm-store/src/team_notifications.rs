//! What a main account's conversation should hear of the tasks it handed out, until the app
//! delivers it: finished, failed, paused or cancelled (only the latest of these per task), and
//! the helper's messages and what the user told the helper (each kept).

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{Row, params};

use crate::Store;
use crate::convert::{millis, parsed, timestamp};
use crate::error::StoreError;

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
