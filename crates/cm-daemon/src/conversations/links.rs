//! Whose sub-session each conversation is, as the store has it down (`conversation_links`): the
//! one place that says so, for the lists and for the rules of sub-sessions alike
//! (`crate::chat`'s `sub_sessions/family.rs`). Those ask while conversations run and can't wait
//! for the store, so [`StoreHandle`](crate::store_handle::StoreHandle) keeps a copy here in step:
//! what a call wrote is in it, and told, before the call is over.
//!
//! Each account has its own. Accounts that share a project's folder list the same conversations,
//! so of one that an account was never told of it goes by what another was told last, as far as
//! it can see the conversation that one is under: a list looks for that among what it lists, and
//! for a conversation that runs it is written down (`sub_sessions/placing.rs`). What one that is
//! deleted was told counts on: the store leaves it in the links of the others (`heirs.rs`).

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, PoisonError, RwLock, RwLockReadGuard};

use cm_model::InstanceId;
use cm_store::{ConversationPlace, ConversationPlaces, KnownCopy, Store, StoreError};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;

use super::index;
use crate::daemon::Daemon;
use crate::errors::Chain;

/// Whose sub-session a conversation is, as its account has it down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Whose {
    /// The account never heard.
    Unheard,
    /// Nobody's: it was taken out from under another.
    Nobodys,
    /// This conversation's.
    Of(String),
}

/// Where a conversation is to whoever looks from an account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Seen {
    /// The conversation it is under; none where it is nobody's.
    pub(crate) parent: Option<String>,
    /// The title it was started with.
    pub(crate) title: Option<String>,
    /// By the word of another account, one that is gone too: it counts only where this one can
    /// see `parent` too.
    pub(crate) is_anothers: bool,
}

/// Whose word an account goes by.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum By {
    /// Its own: it was told itself.
    Itself,
    /// That of another one, which was told last.
    Another,
    /// That of one that is gone, or says nothing of it any more: it is in the account's own links
    /// alone.
    Gone,
}

type Accounts = HashMap<InstanceId, ConversationPlaces>;

/// Every account's links, as last written.
#[derive(Debug)]
pub(crate) struct Links {
    accounts: RwLock<Accounts>,
    /// Every copy for another account (`chat::account_copy`).
    copies: RwLock<HashSet<KnownCopy>>,
    changes: broadcast::Sender<InstanceId>,
}

impl Links {
    pub(crate) fn new() -> Self {
        let (changes, _) = broadcast::channel(256);
        Self {
            accounts: RwLock::default(),
            copies: RwLock::default(),
            changes,
        }
    }

    fn read(&self) -> RwLockReadGuard<'_, Accounts> {
        self.accounts.read().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn whose(&self, instance: InstanceId, session: &str) -> Whose {
        let accounts = self.read();
        let place = accounts.get(&instance).and_then(|of| of.get(session));
        match place.map(|place| &place.parent) {
            None => Whose::Unheard,
            Some(None) => Whose::Nobodys,
            Some(Some(parent)) => Whose::Of(parent.clone()),
        }
    }

    /// Where `session` is to whoever looks from `instance`: where that account was told it is,
    /// else where the one that was told last has it. None where nobody ever said.
    pub(crate) fn seen_from(&self, instance: InstanceId, session: &str) -> Option<Seen> {
        let accounts = self.read();
        let (place, by) = place_in(&accounts, instance, session)?;
        // Those in an account's own links close no circle.
        let is_in_circle =
            |parent: &String| by == By::Another && leads_to(&accounts, instance, parent, session);
        let parent = place.parent.as_ref();
        Some(Seen {
            parent: parent.filter(|parent| !is_in_circle(parent)).cloned(),
            title: place.title.clone(),
            is_anothers: by != By::Itself,
        })
    }

    /// Whether `instance`'s own links alone say where `session` is, though it was not told itself:
    /// one that is gone was told last, or no other says anything of it any more.
    pub(crate) fn is_left(&self, instance: InstanceId, session: &str) -> bool {
        let accounts = self.read();
        let place = place_in(&accounts, instance, session);
        place.is_some_and(|(_, by)| by == By::Gone)
    }

    /// Whether a copy that goes by `id`, that of the first conversation it goes on from, is under
    /// `parent` by `instance`'s own links; but for those the conversation that was in `past` went
    /// on from.
    pub(crate) fn has_copy_under(
        &self,
        instance: InstanceId,
        (id, parent): (&str, &str),
        past: &[&str],
    ) -> bool {
        let copies = self.copies.read().unwrap_or_else(PoisonError::into_inner);
        let copies: Vec<&KnownCopy> = copies.iter().filter(|copy| copy.known_as == id).collect();
        let mut past: HashSet<&str> = past.iter().copied().collect();
        // One copied again and again was in as many at most.
        for _ in &copies {
            let gone_on = copies.iter().filter(|copy| past.contains(&*copy.session));
            let before: Vec<&str> = gone_on.map(|copy| &*copy.copied_from).collect();
            past.extend(before);
        }
        let accounts = self.read();
        let Some(places) = accounts.get(&instance) else {
            return false;
        };
        let mut others = copies.iter().filter(|copy| !past.contains(&*copy.session));
        others.any(|copy| {
            let place = places.get(&copy.session);
            place.is_some_and(|place| place.parent.as_deref() == Some(parent))
        })
    }

    /// Every account whose links change from now on.
    pub(crate) fn subscribe(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    /// Takes over what was written into `store` since the last time.
    pub(crate) fn keep_up(&self, store: &mut Store) {
        let rewritten = match store.rewritten_links() {
            Ok(rewritten) => rewritten,
            Err(error) => {
                tracing::warn!(error = %Chain(&error), "could not read who is whose sub-session");
                return;
            }
        };
        if rewritten.is_empty() {
            return;
        }
        match store.known_copies() {
            Ok(copies) => {
                *self.copies.write().unwrap_or_else(PoisonError::into_inner) = copies;
            }
            Err(error) => {
                tracing::warn!(error = %Chain(&error), "could not read which conversations are copies");
            }
        }
        for (instance, places) in rewritten {
            {
                let accounts = self.accounts.write();
                let mut accounts = accounts.unwrap_or_else(PoisonError::into_inner);
                if places.is_empty() {
                    accounts.remove(&instance);
                } else {
                    accounts.insert(instance, places);
                }
            }
            let _ = self.changes.send(instance);
        }
    }
}

/// Where `session` is as `instance` goes by it, and by whose word: its own first, else what
/// another account was told last, also one that is gone.
fn place_in<'a>(
    accounts: &'a Accounts,
    instance: InstanceId,
    session: &str,
) -> Option<(&'a ConversationPlace, By)> {
    let own = accounts.get(&instance).and_then(|of| of.get(session));
    if let Some(own) = own.filter(|own| own.told_at.is_some()) {
        return Some((own, By::Itself));
    }
    let others = accounts.iter().filter(|(account, _)| **account != instance);
    let told = others.filter_map(|(account, of)| {
        let place = of.get(session)?;
        Some(((place.told_at?, Reverse(*account)), place))
    });
    let latest = told.max_by_key(|(told, _)| *told);
    match (own, latest) {
        (Some(own), Some(((told_at, _), _))) if own.left_at > Some(told_at) => {
            Some((own, By::Gone))
        }
        (_, Some((_, place))) => Some((place, By::Another)),
        (own, None) => own.map(|own| (own, By::Gone)),
    }
}

/// Whether `session` is among those that `from`, itself counted, is under, seen from `instance`.
fn leads_to(accounts: &Accounts, instance: InstanceId, from: &str, session: &str) -> bool {
    let mut passed = HashSet::new();
    let mut at = Some(from);
    while let Some(now) = at.filter(|now| passed.insert(*now)) {
        if now == session {
            return true;
        }
        let place = place_in(accounts, instance, now);
        at = place.and_then(|(place, _)| place.parent.as_deref());
    }
    false
}

/// Takes out the circles an earlier version let into the links.
pub(crate) fn untie(store: &mut Store) -> Result<(), StoreError> {
    let untied = store.untie_conversation_links()?;
    if untied > 0 {
        tracing::info!(untied, "took conversations out of circles of sub-sessions");
    }
    Ok(())
}

/// Tells the windows and the phones of every change of an account's links, whoever made it.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let mut changes = daemon.store.links().subscribe();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        loop {
            let change = changes.recv().await;
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            let changed = match change {
                Ok(instance) => Some(instance),
                Err(RecvError::Lagged(_)) => None,
                Err(RecvError::Closed) => return,
            };
            for (instance, _) in daemon.instances.all_with_ids() {
                if changed.is_none_or(|changed| changed == instance) {
                    index::changed(&daemon, instance);
                }
            }
        }
    });
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
