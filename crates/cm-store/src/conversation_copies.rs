//! The conversations that go on as copies. Claude Code asks whose a conversation another account
//! started is, and taken up there it goes on in a copy with an id of its own. To the person it is
//! the same conversation, so what the app keeps of the original goes along, in one transaction:
//! its sub-sessions and its parent, the title the person gave it, its pin, and what the copy's own
//! record no longer says, which is kept here. Claude Code's own files are never touched.
//!
//! Each account keeps the copies that were made in it. Accounts that share a project's folder
//! list the same conversations, so of one that an account did not copy itself it goes by what
//! another account did last. That still counts when the other one is deleted
//! (`copies_left.rs`): `copied_at` is then below zero.

use std::collections::HashSet;

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::conversation_index::hand_over_links;
use crate::conversation_labels::hand_over_label;
use crate::convert::{millis, timestamp};
use crate::error::StoreError;
use crate::team::require_account;

/// Copies one account keeps; past it the oldest go.
pub const MAX_CONVERSATION_COPIES: usize = 5000;

const COLUMNS: &str = "session_id, copied_from, notes_id, cwd, title, is_title_custom, \
     made_title, abs(copied_at) AS copied_at, \
     (instance_id <> ?1 OR copied_at < 0) AS is_anothers";
/// What an account only heard counts for itself alone.
const COUNTS: &str = "(instance_id = ?1 OR copied_at > 0)";
/// Of the rows of one copy the first counts: the account's own, then the newest of the others.
const BY_WEIGHT: &str = "(instance_id <> ?1 OR copied_at < 0), abs(copied_at) DESC, instance_id";

/// A copy that was made, with what its original was listed with then.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewConversationCopy {
    pub session: String,
    /// The conversation it goes on from.
    pub copied_from: String,
    pub cwd: Option<String>,
    /// What the original was called, but for a title the person gave it in the app.
    pub title: Option<String>,
    /// The person gave it that title in Claude Code.
    pub is_title_custom: bool,
    /// What Claude Code called the copy.
    pub made_title: Option<String>,
}

/// A conversation that goes on as a copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationCopyRecord {
    pub session: String,
    /// The conversation it goes on from; none where the account that asks never heard of it.
    pub copied_from: Option<String>,
    /// The conversation whose id the folder of its shared notes goes by: the first of those that
    /// were copied one after the other. None for anything but a session id.
    pub notes: Option<String>,
    /// The folder the original was listed under.
    pub cwd: Option<String>,
    /// What the original was called, but for a title the person gave it in the app.
    pub title: Option<String>,
    /// The person gave it that title in Claude Code.
    pub is_title_custom: bool,
    /// What Claude Code called the copy: counts for nothing for as long as its record says it.
    pub made_title: Option<String>,
    pub copied_at: Timestamp,
    /// It was made in another account than the one that asks: what that one keeps of the original
    /// did not go along.
    pub is_anothers: bool,
}

/// A copy as the conversation it is a sub-session of knows it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KnownCopy {
    pub session: String,
    /// The conversation it goes on from.
    pub copied_from: String,
    /// The id it goes by there: that of the first it goes on from, deleted or not.
    pub known_as: String,
}

impl ConversationCopyRecord {
    /// The same copy for an account that did not make it: of the first there was where it never
    /// heard of the original, and none where it knows neither.
    pub fn made_again(self) -> Option<NewConversationCopy> {
        Some(NewConversationCopy {
            session: self.session,
            copied_from: self.copied_from.or(self.notes)?,
            cwd: self.cwd,
            title: self.title,
            is_title_custom: self.is_title_custom,
            made_title: self.made_title,
        })
    }
}

impl Store {
    /// The copies the account goes by, newest first, whichever account made them.
    pub fn conversation_copies(
        &self,
        instance: InstanceId,
    ) -> Result<Vec<ConversationCopyRecord>, StoreError> {
        copies(&self.conn, instance, None)
    }

    /// `session` as the account goes by it; none when it is no copy.
    pub fn conversation_copy(
        &self,
        instance: InstanceId,
        session: &str,
    ) -> Result<Option<ConversationCopyRecord>, StoreError> {
        copy_of(&self.conn, instance, session)
    }

    /// Every copy there is, whichever account made it.
    pub fn known_copies(&self) -> Result<HashSet<KnownCopy>, StoreError> {
        let mut statement = self
            .conn
            .prepare_cached("SELECT session_id, copied_from, notes_id FROM conversation_copies")?;
        let copies = statement
            .query_map([], |row| {
                Ok(KnownCopy {
                    session: row.get("session_id")?,
                    copied_from: row.get("copied_from")?,
                    known_as: row.get("notes_id")?,
                })
            })?
            .collect::<Result<_, _>>()?;
        Ok(copies)
    }

    /// `copy.copied_from` goes on as `copy.session`: all that the account keeps of it goes along,
    /// or nothing does. Whether that is news; a copy it knows of itself is left as it is. Ids that
    /// are none, or one conversation twice, are refused.
    pub fn copy_conversation(
        &mut self,
        instance: InstanceId,
        copy: &NewConversationCopy,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        let NewConversationCopy {
            session,
            copied_from,
            ..
        } = copy;
        if !is_session_id(session) || !is_session_id(copied_from) || session == copied_from {
            return Err(StoreError::Corrupt("session_id"));
        }
        let tx = self.conn.transaction()?;
        require_account(&tx, instance)?;
        let known = copy_of(&tx, instance, session)?;
        if known.as_ref().is_some_and(|known| !known.is_anothers) {
            return Ok(false);
        }
        // Where another account made it, that one knows: the original may be gone from here.
        let notes = match known.and_then(|known| known.notes) {
            Some(notes) => notes,
            None => copy_of(&tx, instance, copied_from)?
                .and_then(|original| original.notes)
                .unwrap_or_else(|| copied_from.clone()),
        };
        put(&tx, instance, copy, &notes, millis(now))?;
        hand_over_label(&tx, instance, copied_from, session, now)?;
        hand_over_links(&tx, instance, copied_from, session, now)?;
        drop_oldest(&tx, instance)?;
        tx.commit()?;
        Ok(true)
    }

    /// Forgets what the account keeps of a copy that is gone; whether there was anything. Copies
    /// made of it keep theirs.
    pub fn forget_conversation_copy(
        &mut self,
        instance: InstanceId,
        session: &str,
    ) -> Result<bool, StoreError> {
        let removed = self.conn.execute(
            "DELETE FROM conversation_copies WHERE instance_id = ?1 AND session_id = ?2",
            params![instance.to_string(), session],
        )?;
        Ok(removed > 0)
    }
}

/// A session id as Claude Code writes it, a lower-case hyphenated UUID: one names a folder.
fn is_session_id(text: &str) -> bool {
    uuid::Uuid::try_parse(text).is_ok_and(|id| id.hyphenated().to_string() == text)
}

/// The copies the account goes by, newest first; with `of` only those that one made.
pub(crate) fn copies(
    conn: &Connection,
    instance: InstanceId,
    of: Option<InstanceId>,
) -> Result<Vec<ConversationCopyRecord>, StoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT * FROM (SELECT {COLUMNS}, instance_id, \
         row_number() OVER (PARTITION BY session_id ORDER BY {BY_WEIGHT}) AS nth \
         FROM conversation_copies WHERE {COUNTS}) \
         WHERE nth = 1 AND (?2 IS NULL OR instance_id = ?2) ORDER BY copied_at DESC, session_id"
    ))?;
    let of = of.map(|of| of.to_string());
    let copies = statement
        .query_map(params![instance.to_string(), of], copy_from_row)?
        .collect::<Result<_, _>>()?;
    Ok(copies)
}

/// Past [`MAX_CONVERSATION_COPIES`] the account's oldest go, those it only heard of first.
pub(crate) fn drop_oldest(tx: &Transaction<'_>, instance: InstanceId) -> Result<(), StoreError> {
    let limit = i64::try_from(MAX_CONVERSATION_COPIES).unwrap_or(i64::MAX);
    tx.execute(
        "DELETE FROM conversation_copies WHERE instance_id = ?1 AND session_id IN ( \
         SELECT session_id FROM conversation_copies WHERE instance_id = ?1 \
         ORDER BY copied_at < 0, abs(copied_at) DESC, session_id LIMIT -1 OFFSET ?2)",
        params![instance.to_string(), limit],
    )?;
    Ok(())
}

/// Writes `copy` over what the account had heard of it.
pub(crate) fn put(
    tx: &Transaction<'_>,
    instance: InstanceId,
    copy: &NewConversationCopy,
    notes: &str,
    copied_at: i64,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT OR REPLACE INTO conversation_copies (instance_id, session_id, copied_from, \
         notes_id, cwd, title, is_title_custom, made_title, copied_at) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
        params![
            instance.to_string(),
            copy.session,
            copy.copied_from,
            notes,
            copy.cwd,
            copy.title,
            copy.is_title_custom,
            copy.made_title,
            copied_at
        ],
    )?;
    Ok(())
}

fn copy_of(
    conn: &Connection,
    instance: InstanceId,
    session: &str,
) -> Result<Option<ConversationCopyRecord>, StoreError> {
    let found = conn
        .query_row(
            &format!(
                "SELECT {COLUMNS} FROM conversation_copies WHERE session_id = ?2 AND {COUNTS} \
                 ORDER BY {BY_WEIGHT} LIMIT 1"
            ),
            params![instance.to_string(), session],
            copy_from_row,
        )
        .optional()?;
    Ok(found)
}

fn copy_from_row(row: &Row<'_>) -> rusqlite::Result<ConversationCopyRecord> {
    let id = |column| -> rusqlite::Result<Option<String>> {
        Ok(Some(row.get::<_, String>(column)?).filter(|id| is_session_id(id)))
    };
    Ok(ConversationCopyRecord {
        session: row.get("session_id")?,
        copied_from: id("copied_from")?,
        notes: id("notes_id")?,
        cwd: row.get("cwd")?,
        title: row.get("title")?,
        is_title_custom: row.get("is_title_custom")?,
        made_title: row.get("made_title")?,
        copied_at: timestamp(row, "copied_at")?,
        is_anothers: row.get("is_anothers")?,
    })
}

#[cfg(test)]
#[path = "conversation_copies_tests.rs"]
mod tests;
