//! How the person arranged an account's conversation list: the order they dragged its project
//! folders into, and which conversation each sub-session was started from. Like the labels,
//! kept beside Claude Code's own files, which are never touched for either.

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::error::StoreError;

/// Links one account keeps; past it the oldest go.
pub const MAX_CONVERSATION_LINKS: usize = 5000;

/// A sub-session and the conversation it was started from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationLinkRecord {
    pub session: String,
    pub parent: String,
    /// The title it was started with.
    pub title: Option<String>,
    pub linked_at: Timestamp,
}

impl Store {
    /// The account's project folders in the person's order; empty when they never arranged
    /// them.
    pub fn conversation_project_order(
        &self,
        instance: InstanceId,
    ) -> Result<Vec<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT project FROM conversation_project_order WHERE instance_id = ?1 \
             ORDER BY position",
        )?;
        let projects = statement
            .query_map([instance.to_string()], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(projects)
    }

    /// Replaces the account's order of project folders; an empty list forgets it. Whether it
    /// changed. The caller checks the paths; a path named twice is refused by the table.
    pub fn set_conversation_project_order(
        &mut self,
        instance: InstanceId,
        projects: &[String],
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        require_account(&tx, instance)?;
        let before: Vec<String> = {
            let mut statement = tx.prepare(
                "SELECT project FROM conversation_project_order WHERE instance_id = ?1 \
                 ORDER BY position",
            )?;
            statement
                .query_map([instance.to_string()], |row| row.get(0))?
                .collect::<Result<_, _>>()?
        };
        if before == projects {
            return Ok(false);
        }
        tx.execute(
            "DELETE FROM conversation_project_order WHERE instance_id = ?1",
            [instance.to_string()],
        )?;
        {
            let mut insert = tx.prepare(
                "INSERT INTO conversation_project_order (instance_id, position, project) \
                 VALUES (?1, ?2, ?3)",
            )?;
            for (position, project) in projects.iter().enumerate() {
                let position =
                    i64::try_from(position).map_err(|_| StoreError::Corrupt("position"))?;
                insert.execute(params![instance.to_string(), position, project])?;
            }
        }
        tx.commit()?;
        Ok(true)
    }

    /// The account's links, newest first.
    pub fn conversation_links(
        &self,
        instance: InstanceId,
    ) -> Result<Vec<ConversationLinkRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT session_id, parent_id, title, linked_at FROM conversation_links \
             WHERE instance_id = ?1 ORDER BY linked_at DESC, session_id",
        )?;
        let links = statement
            .query_map([instance.to_string()], link_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(links)
    }

    /// Records that `session` was started from `parent` with `title`, replacing an earlier
    /// link of it. Past [`MAX_CONVERSATION_LINKS`] the oldest are forgotten. Whether anything
    /// changed.
    pub fn link_conversation(
        &mut self,
        instance: InstanceId,
        session: &str,
        parent: &str,
        title: Option<&str>,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        require_account(&tx, instance)?;
        let account = instance.to_string();
        let found: Option<(String, Option<String>)> = tx
            .query_row(
                "SELECT parent_id, title FROM conversation_links \
                 WHERE instance_id = ?1 AND session_id = ?2",
                params![account, session],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if found.as_ref().is_some_and(|(known_parent, known_title)| {
            known_parent == parent && known_title.as_deref() == title
        }) {
            return Ok(false);
        }
        tx.execute(
            "INSERT INTO conversation_links (instance_id, session_id, parent_id, title, \
             linked_at) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (instance_id, session_id) DO UPDATE SET parent_id = excluded.parent_id, \
             title = excluded.title, linked_at = excluded.linked_at",
            params![account, session, parent, title, millis(now)],
        )?;
        let limit = i64::try_from(MAX_CONVERSATION_LINKS).unwrap_or(i64::MAX);
        tx.execute(
            "DELETE FROM conversation_links WHERE instance_id = ?1 AND session_id IN ( \
             SELECT session_id FROM conversation_links WHERE instance_id = ?1 \
             ORDER BY linked_at DESC, session_id LIMIT -1 OFFSET ?2)",
            params![account, limit],
        )?;
        tx.commit()?;
        Ok(true)
    }

    /// Forgets which conversation `session` was started from; whether it was known.
    pub fn unlink_conversation(
        &mut self,
        instance: InstanceId,
        session: &str,
    ) -> Result<bool, StoreError> {
        let removed = self.conn.execute(
            "DELETE FROM conversation_links WHERE instance_id = ?1 AND session_id = ?2",
            params![instance.to_string(), session],
        )?;
        Ok(removed > 0)
    }

    /// Forgets every link of a conversation that is gone: to its parent and from its
    /// sub-sessions. Whether there were any.
    pub fn forget_conversation_links(
        &mut self,
        instance: InstanceId,
        session: &str,
    ) -> Result<bool, StoreError> {
        let removed = self.conn.execute(
            "DELETE FROM conversation_links WHERE instance_id = ?1 \
             AND (session_id = ?2 OR parent_id = ?2)",
            params![instance.to_string(), session],
        )?;
        Ok(removed > 0)
    }
}

fn require_account(tx: &Transaction<'_>, instance: InstanceId) -> Result<(), StoreError> {
    let exists: bool = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM instances WHERE id = ?1)",
        [instance.to_string()],
        |row| row.get(0),
    )?;
    if exists {
        Ok(())
    } else {
        Err(StoreError::NotFound {
            what: "account",
            id: instance.to_string(),
        })
    }
}

fn link_from_row(row: &Row<'_>) -> rusqlite::Result<ConversationLinkRecord> {
    Ok(ConversationLinkRecord {
        session: row.get("session_id")?,
        parent: row.get("parent_id")?,
        title: row.get("title")?,
        linked_at: timestamp(row, "linked_at")?,
    })
}

#[cfg(test)]
#[path = "conversation_index_tests.rs"]
mod tests;
