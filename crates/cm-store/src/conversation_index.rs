//! How the person arranged an account's conversation list: the order they dragged its project
//! folders into, and whose sub-session each conversation is. Like the labels, kept beside
//! Claude Code's own files, which are never touched for either.
//!
//! The links are the one word on who is whose sub-session. A conversation taken out from under
//! another keeps a row that says it is nobody's, so that whoever remembers it differently
//! ([`Store::fill_in_conversation_link`]) does not put it back. No link closes a circle.
//!
//! Each account has its own. Of a conversation it was never told of it goes by what another
//! account was told last (`links_elsewhere.rs`), also where that one is gone (`links_left.rs`),
//! and the row that says so is marked ([`UNTOLD`]).

use std::collections::HashMap;

use cm_model::InstanceId;
use jiff::Timestamp;
use rusqlite::{OptionalExtension, Row, Transaction, params};

use crate::Store;
use crate::convert::{millis, timestamp};
use crate::error::StoreError;
use crate::links_elsewhere::{children_elsewhere, is_told_elsewhere, is_told_since_elsewhere};

/// Links one account keeps; past it the oldest go, those first that it was not told itself.
pub const MAX_CONVERSATION_LINKS: usize = 5000;

/// In a parent's place: the conversation is nobody's sub-session, whoever's it was.
pub(crate) const NOBODY: &str = "";
/// In place of when an account was told: never, it goes by what another account was told. Below
/// it stands when one was told that is gone, which the account goes by: minus that time.
pub(crate) const UNTOLD: i64 = 0;

/// A sub-session and the conversation it is under: the one it was started from, until it was put
/// under another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConversationLinkRecord {
    pub session: String,
    pub parent: String,
    /// The title it was started with.
    pub title: Option<String>,
    /// When the account was told, or the one that is gone it goes by; else the epoch.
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

    /// The account's links, newest first, and those last that it was not told itself.
    pub fn conversation_links(
        &self,
        instance: InstanceId,
    ) -> Result<Vec<ConversationLinkRecord>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT session_id, parent_id, title, abs(linked_at) AS said_at \
             FROM conversation_links WHERE instance_id = ?1 AND parent_id <> ?2 \
             ORDER BY linked_at > 0 DESC, said_at DESC, session_id",
        )?;
        let links = statement
            .query_map(params![instance.to_string(), NOBODY], link_from_row)?
            .collect::<Result<_, _>>()?;
        Ok(links)
    }

    /// Puts `session` under `parent`, wherever it was, with the `title` it was started with: the
    /// one known stays where none is given. Refused where `parent` is below `session` itself.
    /// Past [`MAX_CONVERSATION_LINKS`] the oldest are forgotten. Whether anything changed.
    pub fn link_conversation(
        &mut self,
        instance: InstanceId,
        session: &str,
        parent: &str,
        title: Option<&str>,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        self.write_links(instance, |tx, account| {
            require_account(tx, instance)?;
            if leads_to(tx, account, parent, session)? {
                return Err(StoreError::ConversationCircle);
            }
            put(tx, account, (session, parent, title), Some(now))
        })
    }

    /// As [`Self::link_conversation`], for somebody who only remembers it so: nothing where an
    /// account, this one or another, was told whose sub-session `session` is, or that it is
    /// nobody's, but for a title this one was never told, which tells it nothing else. Whether
    /// anything changed.
    pub fn fill_in_conversation_link(
        &mut self,
        instance: InstanceId,
        session: &str,
        parent: &str,
        title: Option<&str>,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        self.write_links(instance, |tx, account| {
            require_account(tx, instance)?;
            if let Some(known) = row_of(tx, account, session)? {
                let is_untitled = known.is_told() && known.title.is_none();
                let title = title.filter(|_| is_untitled && known.parent == parent);
                return title.map_or(Ok(false), |title| entitle(tx, account, session, title));
            }
            if is_told_elsewhere(tx, account, session)? || leads_to(tx, account, parent, session)? {
                return Ok(false);
            }
            put(tx, account, (session, parent, title), Some(now))
        })
    }

    /// The account goes by what another one was told of `session`: it is under `parent`, or with
    /// none nobody's, until the account is told itself, or this is asked for again. Nothing where
    /// it was told already, or goes by one that is gone and was told later than any other.
    /// Whether anything changed.
    pub fn go_by_conversation_link(
        &mut self,
        instance: InstanceId,
        session: &str,
        parent: Option<&str>,
        title: Option<&str>,
    ) -> Result<bool, StoreError> {
        self.write_links(instance, |tx, account| {
            require_account(tx, instance)?;
            if let Some(known) = row_of(tx, account, session)? {
                let is_left = known.linked_at < UNTOLD;
                if known.is_told() || (is_left && !is_told_since_elsewhere(tx, account, session)?) {
                    return Ok(false);
                }
            }
            let parent = match parent {
                Some(parent) if !leads_to(tx, account, parent, session)? => parent,
                _ => NOBODY,
            };
            let is_changed = put(tx, account, (session, parent, title), None)?;
            // It is the first to go where the account was told of as many as it keeps.
            Ok(is_changed && row_of(tx, account, session)?.is_some())
        })
    }

    /// Takes `session` out from under whatever it is under: it is nobody's sub-session until it is
    /// linked again. Whether anything changed.
    pub fn unlink_conversation(
        &mut self,
        instance: InstanceId,
        session: &str,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        self.write_links(instance, |tx, account| {
            require_account(tx, instance)?;
            put(tx, account, (session, NOBODY, None), Some(now))
        })
    }

    /// Forgets a conversation that is gone: whose sub-session it was, and its own are nobody's.
    /// Whether there were any.
    pub fn forget_conversation_links(
        &mut self,
        instance: InstanceId,
        session: &str,
    ) -> Result<bool, StoreError> {
        self.write_links(instance, |tx, account| forget_links(tx, account, session))
    }

    /// [`hand_over_links`] by itself.
    pub fn hand_over_conversation_links(
        &mut self,
        instance: InstanceId,
        former: &str,
        session: &str,
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        self.write_links(instance, |tx, _| {
            hand_over_links(tx, instance, former, session, now)
        })
    }

    /// `session` goes on from `former` in the same place (`/clear`): it is whose `former` is,
    /// unless the account knows that already, and `open`, those of `former`'s sub-sessions that
    /// go on beside it, are its own from now on. The others stay `former`'s. Whether anything
    /// changed.
    pub fn follow_conversation_links(
        &mut self,
        instance: InstanceId,
        (former, session): (&str, &str),
        open: &[String],
        now: Timestamp,
    ) -> Result<bool, StoreError> {
        self.write_links(instance, |tx, account| {
            let mut is_changed = place_beside(tx, account, former, session, now)?;
            let mut take = tx.prepare(
                "UPDATE conversation_links SET parent_id = ?3, linked_at = ?5 \
                 WHERE instance_id = ?1 AND session_id = ?2 AND parent_id = ?4 \
                 AND session_id <> ?3",
            )?;
            for child in open {
                let moved = take.execute(params![account, child, session, former, millis(now)])?;
                is_changed |= moved > 0;
            }
            Ok(is_changed)
        })
    }

    /// Takes the circles out of the links, which nothing kept out once: of each the oldest link
    /// goes. How many went.
    pub fn untie_conversation_links(&mut self) -> Result<usize, StoreError> {
        let mut untied = 0;
        for instance in self.list_instances()? {
            for session in closing_circles(&self.conversation_links(instance.id)?) {
                let is_untied = self.write_links(instance.id, |tx, account| {
                    let nobodys = tx.execute(
                        "UPDATE conversation_links SET parent_id = ?3 \
                         WHERE instance_id = ?1 AND session_id = ?2",
                        params![account, session, NOBODY],
                    )?;
                    Ok(nobodys > 0)
                })?;
                untied += usize::from(is_untied);
            }
        }
        Ok(untied)
    }

    /// One change of the account's links, kept only where `change` says that it is one.
    fn write_links(
        &mut self,
        instance: InstanceId,
        change: impl FnOnce(&Transaction<'_>, &str) -> Result<bool, StoreError>,
    ) -> Result<bool, StoreError> {
        let tx = self.conn.transaction()?;
        let is_changed = change(&tx, &instance.to_string())?;
        if is_changed {
            tx.commit()?;
        }
        Ok(is_changed)
    }
}

/// A conversation that went by `former` goes by `session` from now on, where `former` may be
/// there still: its sub-sessions are `session`'s, those too that only another account was told
/// of, and `session` is whose `former` is, unless the account knows that already. `former` keeps
/// its own place. Whether anything changed, for a change that goes on in `tx`.
pub(crate) fn hand_over_links(
    tx: &Transaction<'_>,
    instance: InstanceId,
    former: &str,
    session: &str,
    now: Timestamp,
) -> Result<bool, StoreError> {
    let account = instance.to_string();
    // First whom it takes along: it goes under none of them.
    go_by_children(tx, &account, former, session)?;
    let is_placed = place_beside(tx, &account, former, session, now)?;
    let taken = tx.execute(
        "UPDATE conversation_links SET parent_id = ?3, linked_at = ?4 \
         WHERE instance_id = ?1 AND parent_id = ?2 AND session_id <> ?3",
        params![account, former, session, millis(now)],
    )?;
    Ok(is_placed || taken > 0)
}

/// Of the conversations the account goes by another's word on, those that one has under `former`
/// are under it here as well, and no others.
fn go_by_children(
    tx: &Transaction<'_>,
    account: &str,
    former: &str,
    session: &str,
) -> Result<(), StoreError> {
    tx.execute(
        "DELETE FROM conversation_links WHERE instance_id = ?1 AND parent_id = ?2 \
         AND linked_at <= ?3 AND EXISTS ( \
           SELECT 1 FROM instances CROSS JOIN conversation_links AS told \
           ON told.instance_id = instances.id AND told.session_id = conversation_links.session_id \
           WHERE instances.id <> ?1 AND told.linked_at > ?3 \
           AND told.linked_at >= -conversation_links.linked_at)",
        params![account, former, UNTOLD],
    )?;
    for child in children_elsewhere(tx, account, former)? {
        if child.session != session && !leads_to(tx, account, former, &child.session)? {
            let place = (&*child.session, former, child.title.as_deref());
            put(tx, account, place, None)?;
        }
    }
    Ok(())
}

/// The conversation `session` of the account is gone, and so is whose sub-session it was; its own
/// are nobody's. Whether there were any.
pub(crate) fn forget_links(
    tx: &Transaction<'_>,
    account: &str,
    session: &str,
) -> Result<bool, StoreError> {
    let own = tx.execute(
        "DELETE FROM conversation_links WHERE instance_id = ?1 AND session_id = ?2",
        params![account, session],
    )?;
    let left = tx.execute(
        "UPDATE conversation_links SET parent_id = ?3 WHERE instance_id = ?1 AND parent_id = ?2",
        params![account, session, NOBODY],
    )?;
    Ok(own + left > 0)
}

/// A conversation as the account has it down.
struct Known {
    /// Whom it is under, [`NOBODY`] too.
    parent: String,
    /// The title it was started with.
    title: Option<String>,
    /// As in the table: see [`UNTOLD`].
    linked_at: i64,
}

impl Known {
    /// Else the account goes by what another one was told.
    fn is_told(&self) -> bool {
        self.linked_at > UNTOLD
    }
}

/// None where the account never heard of `session`.
fn row_of(tx: &Transaction<'_>, account: &str, session: &str) -> Result<Option<Known>, StoreError> {
    let row = tx
        .query_row(
            "SELECT parent_id, title, linked_at FROM conversation_links \
             WHERE instance_id = ?1 AND session_id = ?2",
            params![account, session],
            |row| {
                Ok(Known {
                    parent: row.get(0)?,
                    title: row.get(1)?,
                    linked_at: row.get(2)?,
                })
            },
        )
        .optional()?;
    Ok(row)
}

/// The title `session` was started with, and not when the account was told where it is: the others
/// go by whoever was told that last.
fn entitle(
    tx: &Transaction<'_>,
    account: &str,
    session: &str,
    title: &str,
) -> Result<bool, StoreError> {
    let named = tx.execute(
        "UPDATE conversation_links SET title = ?3 WHERE instance_id = ?1 AND session_id = ?2",
        params![account, session, title],
    )?;
    Ok(named > 0)
}

/// Writes the row of a conversation, with the title it had where none is given: what the account
/// was told at `told`, or without that what it goes by. Whether it is another than it was, or the
/// account was told last again where another was told since.
fn put(
    tx: &Transaction<'_>,
    account: &str,
    (session, parent, title): (&str, &str, Option<&str>),
    told: Option<Timestamp>,
) -> Result<bool, StoreError> {
    let is_same = row_of(tx, account, session)?.is_some_and(|known| {
        known.parent == parent
            && (title.is_none() || known.title.as_deref() == title)
            && (known.is_told() || told.is_none())
    });
    if is_same && !(told.is_some() && is_told_since_elsewhere(tx, account, session)?) {
        return Ok(false);
    }
    let linked_at = told.map_or(UNTOLD, millis);
    upsert(tx, account, (session, parent, title), linked_at)?;
    forget_oldest(tx, account)?;
    Ok(true)
}

pub(crate) fn upsert(
    tx: &Transaction<'_>,
    account: &str,
    (session, parent, title): (&str, &str, Option<&str>),
    linked_at: i64,
) -> Result<(), StoreError> {
    let mut statement = tx.prepare_cached(
        "INSERT INTO conversation_links (instance_id, session_id, parent_id, title, linked_at) \
         VALUES (?1, ?2, ?3, ?4, ?5) \
         ON CONFLICT (instance_id, session_id) DO UPDATE SET parent_id = excluded.parent_id, \
         title = coalesce(excluded.title, title), linked_at = excluded.linked_at",
    )?;
    statement.execute(params![account, session, parent, title, linked_at])?;
    Ok(())
}

/// Past [`MAX_CONVERSATION_LINKS`] the oldest go, those first that the account was not told
/// itself.
pub(crate) fn forget_oldest(tx: &Transaction<'_>, account: &str) -> Result<(), StoreError> {
    let limit = i64::try_from(MAX_CONVERSATION_LINKS).unwrap_or(i64::MAX);
    tx.execute(
        "DELETE FROM conversation_links WHERE instance_id = ?1 AND session_id IN ( \
         SELECT session_id FROM conversation_links WHERE instance_id = ?1 \
         ORDER BY linked_at > 0 DESC, abs(linked_at) DESC, session_id LIMIT -1 OFFSET ?2)",
        params![account, limit],
    )?;
    Ok(())
}

/// Whether `session` is among those that `from`, itself counted, is under.
pub(crate) fn leads_to(
    tx: &Transaction<'_>,
    account: &str,
    from: &str,
    session: &str,
) -> Result<bool, StoreError> {
    // `UNION` takes each once: it ends in a circle too.
    let is_there = tx.query_row(
        "WITH RECURSIVE above (session) AS ( \
           SELECT ?2 UNION \
           SELECT parent_id FROM conversation_links JOIN above ON session_id = above.session \
           WHERE instance_id = ?1 AND parent_id <> ?4) \
         SELECT EXISTS (SELECT 1 FROM above WHERE session = ?3)",
        params![account, from, session, NOBODY],
        |row| row.get(0),
    )?;
    Ok(is_there)
}

/// `session`, which goes on from `former`, is whose `former` is, unless the account knows better,
/// also by another's word: under `former` itself, or below it, is no better.
fn place_beside(
    tx: &Transaction<'_>,
    account: &str,
    former: &str,
    session: &str,
    now: Timestamp,
) -> Result<bool, StoreError> {
    if former == session {
        return Ok(false);
    }
    let own = row_of(tx, account, session)?;
    let is_known = match &own {
        Some(known) => !leads_to(tx, account, &known.parent, former)?,
        // An old conversation, taken up again in the place of `former` (`/resume`).
        None => is_told_elsewhere(tx, account, session)?,
    };
    if is_known {
        return Ok(false);
    }
    let beside = match row_of(tx, account, former)? {
        Some(known) if leads_to(tx, account, &known.parent, session)? => None,
        known => known,
    };
    if own.is_none() && beside.is_none() {
        return Ok(false);
    }
    // Heard to be nobody's, `former` may be under one that this account can't see: that is no word
    // for the others to go by.
    let is_hearsay = own.is_none()
        && beside
            .as_ref()
            .is_some_and(|known| !known.is_told() && known.parent == NOBODY);
    let own_title = own.and_then(|known| known.title);
    let (parent, title) = beside.map_or_else(
        || (NOBODY.to_owned(), None),
        |known| (known.parent, known.title),
    );
    let title = own_title.or(title);
    let place = (session, &*parent, title.as_deref());
    put(tx, account, place, (!is_hearsay).then_some(now))
}

/// Of `links`, the newest first, those that close a circle with newer ones.
fn closing_circles(links: &[ConversationLinkRecord]) -> Vec<String> {
    let mut parents: HashMap<&str, &str> = HashMap::with_capacity(links.len());
    let mut closing = Vec::new();
    for link in links {
        let mut above = Some(link.parent.as_str());
        while let Some(session) = above.filter(|session| *session != link.session) {
            above = parents.get(session).copied();
        }
        if above.is_some() {
            closing.push(link.session.clone());
        } else {
            parents.insert(&link.session, &link.parent);
        }
    }
    closing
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
        linked_at: timestamp(row, "said_at")?,
    })
}

#[cfg(test)]
#[path = "conversation_index_tests.rs"]
mod tests;
