//! What the other accounts were told of whose sub-session a conversation is. Accounts that share a
//! project's folder list the same conversations and may each go on with them, while the links are
//! kept by account (`conversation_index.rs`): one that was never told of a conversation goes by
//! what another was told last. Of one that was deleted since, that is in the account's own links
//! (`links_left.rs`), and counts with the others by when it was told.

use std::collections::HashSet;

use cm_model::InstanceId;
use rusqlite::{Transaction, params};

use crate::Store;
use crate::conversation_index::{NOBODY, UNTOLD};
use crate::error::StoreError;

/// What an account was told last of a conversation.
pub(crate) struct Word {
    pub(crate) session: String,
    /// Whom it is under, [`NOBODY`] too.
    pub(crate) parent: String,
    /// The title it was started with.
    pub(crate) title: Option<String>,
    /// In milliseconds since the epoch.
    pub(crate) told_at: i64,
}

impl Store {
    /// Which of `sessions` an account but `instance` was told of itself: whose sub-session it is,
    /// or that another is its own.
    pub fn conversations_told_elsewhere(
        &self,
        instance: InstanceId,
        sessions: &HashSet<String>,
    ) -> Result<HashSet<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT session_id FROM conversation_links WHERE instance_id <> ?1 AND linked_at > ?2 \
             UNION SELECT parent_id FROM conversation_links \
             WHERE instance_id <> ?1 AND linked_at > ?2 AND parent_id <> ?3",
        )?;
        let mut told = statement
            .query_map(params![instance.to_string(), UNTOLD, NOBODY], |row| {
                row.get(0)
            })?
            .collect::<Result<HashSet<String>, _>>()?;
        told.retain(|session| sessions.contains(session));
        Ok(told)
    }
}

/// Whether an account but `account` was told whose sub-session `session` is, or that it is
/// nobody's.
pub(crate) fn is_told_elsewhere(
    tx: &Transaction<'_>,
    account: &str,
    session: &str,
) -> Result<bool, StoreError> {
    // The links have no index by session alone: each account is looked up by itself.
    let is_told = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM instances CROSS JOIN conversation_links \
         ON conversation_links.instance_id = instances.id AND session_id = ?2 \
         WHERE instances.id <> ?1 AND linked_at > ?3)",
        params![account, session, UNTOLD],
        |row| row.get(0),
    )?;
    Ok(is_told)
}

/// Whether another account was told whose sub-session `session` is, or that it is nobody's, since
/// `account` was, or the one that is gone it goes by. Where it was told itself the others may go
/// by one that is gone too: what that one was told counts as well.
pub(crate) fn is_told_since_elsewhere(
    tx: &Transaction<'_>,
    account: &str,
    session: &str,
) -> Result<bool, StoreError> {
    let is_told = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM conversation_links AS own CROSS JOIN instances \
         CROSS JOIN conversation_links AS theirs \
         ON theirs.instance_id = instances.id AND theirs.session_id = own.session_id \
         WHERE own.instance_id = ?1 AND own.session_id = ?2 AND instances.id <> ?1 \
         AND (theirs.linked_at > ?3 OR theirs.linked_at < ?3 AND own.linked_at > ?3) \
         AND abs(theirs.linked_at) >= abs(own.linked_at))",
        params![account, session, UNTOLD],
        |row| row.get(0),
    )?;
    Ok(is_told)
}

/// The conversations that are under `parent` by another account's word, where `account` goes by
/// that.
pub(crate) fn children_elsewhere(
    tx: &Transaction<'_>,
    account: &str,
    parent: &str,
) -> Result<Vec<Word>, StoreError> {
    words(tx, account, ("parent_id", parent))
}

/// What `account` goes by of what `other` was told.
pub(crate) fn words_of(
    tx: &Transaction<'_>,
    account: &str,
    other: InstanceId,
) -> Result<Vec<Word>, StoreError> {
    words(tx, account, ("instance_id", &other.to_string()))
}

/// Of each conversation what an account but `account` was told last, of those where its `column`
/// is `value`. Not where `account` was told itself, or goes by one that is gone, told later.
fn words(
    tx: &Transaction<'_>,
    account: &str,
    (column, value): (&str, &str),
) -> Result<Vec<Word>, StoreError> {
    let mut statement = tx.prepare_cached(&format!(
        "SELECT session_id, parent_id, title, linked_at FROM ( \
           SELECT instance_id, session_id, parent_id, title, linked_at, row_number() OVER ( \
             PARTITION BY session_id ORDER BY linked_at DESC, instance_id) AS nth \
           FROM conversation_links WHERE instance_id <> ?1 AND linked_at > ?3) AS told \
         WHERE nth = 1 AND {column} = ?2 AND NOT EXISTS ( \
           SELECT 1 FROM conversation_links AS own \
           WHERE own.instance_id = ?1 AND own.session_id = told.session_id \
           AND (own.linked_at > ?3 OR -own.linked_at > told.linked_at)) \
         ORDER BY session_id"
    ))?;
    let words = statement
        .query_map(params![account, value, UNTOLD], |row| {
            Ok(Word {
                session: row.get(0)?,
                parent: row.get(1)?,
                title: row.get(2)?,
                told_at: row.get(3)?,
            })
        })?
        .collect::<Result<_, _>>()?;
    Ok(words)
}

#[cfg(test)]
#[path = "links_elsewhere_tests.rs"]
mod tests;
