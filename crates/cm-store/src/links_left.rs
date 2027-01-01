//! What stays of whose sub-session a conversation is once the account that was told so is deleted.
//! An account that went by its word (`links_elsewhere.rs`) goes on by it: the place it saw each
//! conversation in is put down as its own, with when that one was told, until it is told itself
//! or another account is told later. Only of those it can see, which the daemon looks up just
//! before: of the deleted account's others neither an id nor a title stays.

use std::collections::HashSet;

use cm_model::InstanceId;
use rusqlite::{Transaction, params};

use crate::Store;
use crate::conversation_index::{NOBODY, UNTOLD, forget_oldest, leads_to, upsert};
use crate::error::StoreError;
use crate::links_elsewhere::words_of;

/// An account that stays as another one is deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Heir {
    pub instance: InstanceId,
    /// Which of the conversations that one knows it can see too. None where nobody could tell: it
    /// is left their ids then, which its lists show of none it can't see, and no titles.
    pub sees: Option<HashSet<String>>,
}

impl Store {
    /// The conversations whose place the account was told, and those they are under.
    pub fn conversations_told_of(
        &self,
        instance: InstanceId,
    ) -> Result<HashSet<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT session_id FROM conversation_links WHERE instance_id = ?1 AND linked_at > ?2 \
             UNION SELECT parent_id FROM conversation_links \
             WHERE instance_id = ?1 AND linked_at > ?2 AND parent_id <> ?3",
        )?;
        let sessions = statement
            .query_map(params![instance.to_string(), UNTOLD, NOBODY], |row| {
                row.get(0)
            })?
            .collect::<Result<_, _>>()?;
        Ok(sessions)
    }
}

/// Leaves `heirs` what each of them goes by of `deleted`'s links, for a change that goes on in
/// `tx`.
pub(crate) fn leave_links(
    tx: &Transaction<'_>,
    deleted: InstanceId,
    heirs: &[Heir],
) -> Result<(), StoreError> {
    for heir in heirs.iter().filter(|heir| heir.instance != deleted) {
        let account = heir.instance.to_string();
        let mut words = words_of(tx, &account, deleted)?;
        match &heir.sees {
            Some(sees) => {
                words.retain(|word| sees.contains(&word.session));
                for word in &mut words {
                    if !sees.contains(&word.parent) {
                        NOBODY.clone_into(&mut word.parent);
                    }
                }
            }
            None => words.iter_mut().for_each(|word| word.title = None),
        }
        // What the account went by of these before counts no more, also where it closes a circle.
        for word in &words {
            let nobodys = (&*word.session, NOBODY, word.title.as_deref());
            upsert(tx, &account, nobodys, -word.told_at)?;
        }
        for word in words.iter().filter(|word| word.parent != NOBODY) {
            if !leads_to(tx, &account, &word.parent, &word.session)? {
                let place = (&*word.session, &*word.parent, None);
                upsert(tx, &account, place, -word.told_at)?;
            }
        }
        if !words.is_empty() {
            forget_oldest(tx, &account)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "links_left_tests.rs"]
mod tests;
