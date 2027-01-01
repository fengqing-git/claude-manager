//! Whose sub-session every conversation is, for whoever keeps a copy of it at hand. The database
//! itself notes each account whose links are written, whoever writes them and in whatever
//! transaction, so that no change can miss the copy.

use std::collections::HashMap;

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{Connection, Row, params};

use crate::Store;
use crate::conversation_index::{NOBODY, UNTOLD};
use crate::convert::{optional_timestamp, parsed};
use crate::error::StoreError;

/// Where an account has a conversation down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationPlace {
    /// The conversation it is under; none where it is nobody's.
    pub parent: Option<String>,
    /// The title it was started with.
    pub title: Option<String>,
    /// None where the account goes by what another one was told.
    pub told_at: Option<Timestamp>,
    /// When that one was told, where it is gone.
    pub left_at: Option<Timestamp>,
}

/// An account's conversations the links know, by their sessions.
pub type ConversationPlaces = HashMap<String, ConversationPlace>;

/// Kept beside the database, for as long as it is open. An upsert decides for its triggers what
/// happens on a conflict, so these run into none.
const WATCH: &str = "\
CREATE TEMP TABLE written_links (instance_id TEXT PRIMARY KEY) STRICT, WITHOUT ROWID;
CREATE TEMP TRIGGER link_added AFTER INSERT ON main.conversation_links BEGIN
  INSERT INTO written_links SELECT NEW.instance_id
  WHERE NEW.instance_id NOT IN (SELECT instance_id FROM written_links);
END;
CREATE TEMP TRIGGER link_changed AFTER UPDATE ON main.conversation_links BEGIN
  INSERT INTO written_links SELECT NEW.instance_id
  WHERE NEW.instance_id NOT IN (SELECT instance_id FROM written_links);
END;
CREATE TEMP TRIGGER link_removed AFTER DELETE ON main.conversation_links BEGIN
  INSERT INTO written_links SELECT OLD.instance_id
  WHERE OLD.instance_id NOT IN (SELECT instance_id FROM written_links);
END;
INSERT INTO written_links SELECT DISTINCT instance_id FROM main.conversation_links;
";

/// From now on every account whose links are written is noted; those that have any are to begin
/// with.
pub(crate) fn watch(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(WATCH)
}

impl Store {
    /// The links of each account where they were written since this was asked last, all of them
    /// the first time.
    pub fn rewritten_links(&mut self) -> Result<Vec<(InstanceId, ConversationPlaces)>, StoreError> {
        let accounts: Vec<InstanceId> = {
            let mut statement = self
                .conn
                .prepare_cached("SELECT instance_id FROM temp.written_links")?;
            statement
                .query_map([], |row| {
                    parsed(row, "instance_id", str::parse::<InstanceId>)
                })?
                .collect::<Result<_, _>>()?
        };
        if accounts.is_empty() {
            return Ok(Vec::new());
        }
        let links = accounts
            .into_iter()
            .map(|account| Ok((account, self.conversation_places(account)?)))
            .collect::<Result<_, StoreError>>()?;
        self.conn.execute("DELETE FROM temp.written_links", [])?;
        Ok(links)
    }

    fn conversation_places(&self, instance: InstanceId) -> Result<ConversationPlaces, StoreError> {
        let mut statement = self.conn.prepare_cached(
            "SELECT session_id, nullif(parent_id, ?2) AS parent_id, title, \
             CASE WHEN linked_at > ?3 THEN linked_at END AS told_at, \
             CASE WHEN linked_at < ?3 THEN -linked_at END AS left_at \
             FROM conversation_links WHERE instance_id = ?1",
        )?;
        let places = statement
            .query_map(params![instance.to_string(), NOBODY, UNTOLD], |row| {
                Ok((row.get("session_id")?, place_from_row(row)?))
            })?
            .collect::<Result<_, _>>()?;
        Ok(places)
    }
}

fn place_from_row(row: &Row<'_>) -> rusqlite::Result<ConversationPlace> {
    Ok(ConversationPlace {
        parent: row.get("parent_id")?,
        title: row.get("title")?,
        told_at: optional_timestamp(row, "told_at")?,
        left_at: optional_timestamp(row, "left_at")?,
    })
}

#[cfg(test)]
#[path = "link_copy_tests.rs"]
mod tests;
