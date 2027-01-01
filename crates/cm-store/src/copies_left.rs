//! What a deleted account leaves to the others of the copies that were made in it. One that lists
//! such a copy without having made it goes by what that account did (`conversation_copies.rs`):
//! without it the copy would be `… (Branch)` there again, and what is kept of the original would
//! never go along. So it is written down as heard, with the time it was made, but for what the
//! deleted account alone could see.

use std::collections::HashSet;

use cm_model::InstanceId;
use rusqlite::Transaction;

use crate::Store;
use crate::conversation_copies::{NewConversationCopy, copies, drop_oldest, put};
use crate::convert::millis;
use crate::error::StoreError;
use crate::links_left::Heir;

impl Store {
    /// The conversations that the copies made in the account are and come from: which of them
    /// another one sees decides what it is left.
    pub fn conversations_copied_in(&self, instance: InstanceId) -> Result<Vec<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT session_id FROM conversation_copies WHERE instance_id = ?1 \
             UNION SELECT copied_from FROM conversation_copies WHERE instance_id = ?1 \
             UNION SELECT notes_id FROM conversation_copies WHERE instance_id = ?1",
        )?;
        let sessions = statement
            .query_map([instance.to_string()], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        Ok(sessions)
    }
}

/// `leaving` is about to go: each of `heirs` keeps those of its copies that it goes by and lists.
/// Of an original that it neither lists nor keeps anything of it is not left the id, and where
/// its list could not be had it is left ids alone.
pub(crate) fn leave_copies(
    tx: &Transaction<'_>,
    leaving: InstanceId,
    heirs: &[Heir],
) -> Result<(), StoreError> {
    for heir in heirs {
        let kept = kept_by(tx, heir.instance)?;
        let sees = heir.sees.as_ref();
        let is_known = |id: &String| sees.is_none_or(|sees| sees.contains(id) || kept.contains(id));
        for copy in copies(tx, heir.instance, Some(leaving))? {
            if sees.is_some_and(|sees| !sees.contains(&copy.session)) {
                continue;
            }
            let has_list = sees.is_some();
            let left = NewConversationCopy {
                session: copy.session,
                copied_from: copy.copied_from.filter(is_known).unwrap_or_default(),
                cwd: copy.cwd.filter(|_| has_list),
                title: copy.title.filter(|_| has_list),
                is_title_custom: copy.is_title_custom && has_list,
                made_title: copy.made_title.filter(|_| has_list),
            };
            let notes = copy.notes.filter(is_known).unwrap_or_default();
            put(tx, heir.instance, &left, &notes, -millis(copy.copied_at))?;
        }
        drop_oldest(tx, heir.instance)?;
    }
    Ok(())
}

/// The conversations that the account keeps anything of itself.
fn kept_by(tx: &Transaction<'_>, instance: InstanceId) -> Result<HashSet<String>, StoreError> {
    let mut statement = tx.prepare(
        "SELECT session_id FROM conversation_links WHERE instance_id = ?1 \
         UNION SELECT parent_id FROM conversation_links WHERE instance_id = ?1 \
         UNION SELECT session_id FROM conversation_labels WHERE instance_id = ?1 \
         UNION SELECT session_id FROM conversation_copies WHERE instance_id = ?1 \
         UNION SELECT copied_from FROM conversation_copies WHERE instance_id = ?1 \
         UNION SELECT notes_id FROM conversation_copies WHERE instance_id = ?1",
    )?;
    let kept = statement
        .query_map([instance.to_string()], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(kept)
}

#[cfg(test)]
#[path = "copies_left_tests.rs"]
mod tests;
