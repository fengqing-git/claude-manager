//! The accounts' conversations with agy that the app does not have open: which there are, those
//! that somebody began in a terminal too. agy itself is asked, through `cm_instance`, and what it
//! says goes into the database, so that the lists are there while Linux is off.
//!
//! Nobody is told what agy does in a terminal. So while somebody looks at an account's list, its
//! Linux is asked now and then whether anything changed, and agy only where something did. That
//! never starts Linux.

mod copies;
mod forking;
mod listed;
mod past;
mod removal;

pub(crate) use self::copies::written;
pub(crate) use self::forking::{Until, fork_in_time};
pub(crate) use self::past::take_in_within;
pub(crate) use self::removal::{Removed, delete};

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use cm_instance::AgyInstall;
use cm_model::{InstanceId, Provider};
use cm_proto::{ApiError, ErrorCode, ProviderProblem};
use cm_store::{ProviderConversation, Store, StoreError};
use jiff::Timestamp;
use tokio::sync::Notify;
use tokio::sync::broadcast::error::RecvError;
use tokio::time::Instant;

use super::AGY;
use super::ready::is_anybody;
use crate::daemon::Daemon;
use crate::providers::accounts::ProviderAccounts;
use crate::runtime::Account;

/// How old what was read may be for whoever looks at the list.
const AGE: Duration = Duration::from_secs(60);

/// What is known of each account's.
#[derive(Default)]
pub(crate) struct Conversations {
    accounts: Mutex<HashMap<InstanceId, Arc<Held>>>,
    /// Accounts whose list somebody looks at.
    looked_at: Mutex<HashSet<InstanceId>>,
    wanted: Notify,
}

#[derive(Default)]
struct Held {
    /// Locked by whoever reads or changes them in its Linux: one at a time.
    read: tokio::sync::Mutex<Read>,
    /// The same by whoever reads what was said in one.
    past: tokio::sync::Mutex<()>,
    /// By whoever keeps those that nobody waits for.
    keeping: tokio::sync::Mutex<()>,
}

/// As they were read last.
#[derive(Default)]
struct Read {
    at: Option<Instant>,
    /// What Linux had then.
    mark: Option<String>,
    /// Those whose copies lack something since.
    waiting: Vec<past::Stale>,
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every change leaves what is held whole.
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Conversations {
    fn of(&self, id: InstanceId) -> Arc<Held> {
        Arc::clone(lock(&self.accounts).entry(id).or_default())
    }

    /// Somebody looks at the list of `id`: what changed in a terminal gets into it soon.
    pub(crate) fn look_at_list(&self, id: InstanceId) {
        lock(&self.looked_at).insert(id);
        self.wanted.notify_one();
    }

    fn take_looked_at(&self) -> HashSet<InstanceId> {
        std::mem::take(&mut lock(&self.looked_at))
    }

    fn keep_only(&self, ids: &[InstanceId]) {
        lock(&self.accounts).retain(|id, _| ids.contains(id));
    }
}

/// Reads the lists that somebody looks at, and deletes what waited for Linux, until the daemon
/// stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let shutdown = daemon.shutdown.clone();
    let mut changes = daemon.agy.changes();
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        loop {
            let Some(up) = daemon.upgrade() else {
                return;
            };
            let conversations = Arc::clone(&up.conversation_index.agy);
            let all = up.instances.all_with_ids().into_iter();
            conversations.keep_only(&all.map(|(id, _)| id).collect::<Vec<_>>());
            for id in conversations.take_looked_at() {
                // One account that takes long keeps no other waiting.
                tokio::spawn(look(Arc::clone(&up), id));
            }
            drop(up);
            let changed = tokio::select! {
                () = shutdown.cancelled() => return,
                () = conversations.wanted.notified() => continue,
                changed = changes.recv() => changed,
            };
            let Some(up) = daemon.upgrade() else {
                return;
            };
            let changed = match changed {
                Ok(id) => vec![id],
                Err(RecvError::Lagged(_)) => {
                    let all = up.instances.all_with_ids().into_iter();
                    all.map(|(id, _)| id).collect()
                }
                Err(RecvError::Closed) => return,
            };
            for id in changed {
                if installed(&up, id).is_some() {
                    tokio::spawn(removal::finish(Arc::clone(&up), id));
                }
            }
        }
    });
}

/// Those that the account's list has: none that nobody ever spoke in, and none while the account
/// has no agy, though it may still have what was said with it.
pub(crate) fn in_list(
    store: &Store,
    id: InstanceId,
) -> Result<Vec<ProviderConversation>, StoreError> {
    let instance = store.instance(id)?;
    if !instance.is_some_and(|instance| instance.has(AGY)) {
        return Ok(Vec::new());
    }
    let mut noted = store.provider_conversations(id, AGY)?;
    noted.retain(listed::is_spoken_in);
    Ok(noted)
}

/// Reads the list of `id`, unless that was done just now, or cannot be.
async fn look(daemon: Arc<Daemon>, id: InstanceId) {
    let held = daemon.conversation_index.agy.of(id);
    let Ok(mut read) = held.read.try_lock() else {
        return;
    };
    let now = Instant::now();
    if read.at.is_some_and(|at| now < at + AGE) {
        return;
    }
    let Some(account) = askable(&daemon, id) else {
        return;
    };
    read.at = Some(now);
    let shutdown = daemon.shutdown.clone();
    let reading = read_list(&daemon, id, &account, &mut read);
    match shutdown.run_until_cancelled(reading).await {
        Some(Ok(true)) => crate::conversations::index_changed(&daemon, id),
        Some(Err(error)) if error.code != ErrorCode::InstanceNotRunning => {
            tracing::debug!(instance = %id, code = %error.code, reason = %error.message, "could not read the conversations with agy");
        }
        None | Some(Ok(false) | Err(_)) => {}
    }
    // Those that take long are kept by whoever began that.
    let Ok(_keeping) = held.keeping.try_lock() else {
        return;
    };
    let settled = past::settled(&mut read.waiting, Timestamp::now());
    drop(read);
    past::take_in_all(daemon, id, settled).await;
}

/// The account, where its agy can be asked for its list: its Linux runs, and somebody is signed in
/// whom Google did not switch off.
fn askable(daemon: &Daemon, id: InstanceId) -> Option<Account> {
    let status = daemon.agy.status(id)?;
    let is_suspended = matches!(status.problem, Some(ProviderProblem::Suspended { .. }));
    if !is_anybody(&status.sign_in) || is_suspended {
        return None;
    }
    installed(daemon, id)
}

/// The account, where its Linux runs and has agy.
fn installed(daemon: &Daemon, id: InstanceId) -> Option<Account> {
    let handle = daemon.instances.get(id)?;
    let account = handle.account()?;
    let is_installed = matches!(*account.agy_install().borrow(), AgyInstall::Ready { .. });
    is_installed.then(|| account.clone())
}

/// Whether anything of the list is new.
async fn read_list(
    daemon: &Daemon,
    id: InstanceId,
    account: &Account,
    read: &mut Read,
) -> Result<bool, ApiError> {
    // One that is noted from now on Linux may not have had yet when it said which there are.
    let before = noted(daemon, id).await?;
    let listing = account.agy_conversations(read.mark.as_deref()).await?;
    let Some(found) = listing.found else {
        return Ok(false);
    };
    let there: HashSet<String> = found.there.into_iter().collect();
    let gone: Vec<String> = before
        .iter()
        .map(|one| one.conversation.clone())
        .filter(|one| !there.contains(one) && daemon.chat.live_session(id, one).is_none())
        .collect();
    let said = found.listed.iter().filter_map(|one| {
        Some(past::Stale {
            conversation: one.conversation.clone(),
            stamp: one.stamp.clone(),
            updated_at: one.updated_at.as_deref()?.parse().ok()?,
        })
    });
    read.waiting = past::stale(daemon, id, said.collect()).await?;
    let new: Vec<ProviderConversation> = found
        .listed
        .into_iter()
        .filter_map(listed::noted)
        .filter(|one| !before.iter().any(|known| listed::is_known(known, one)))
        .collect();
    read.mark = Some(listing.mark);
    settle_copies(daemon, id, there).await;
    if gone.is_empty() && new.is_empty() {
        return Ok(false);
    }
    tracing::info!(instance = %id, new = new.len(), gone = gone.len(), "conversations with agy changed outside the app");
    daemon
        .store
        .call(move |store| {
            for one in &new {
                store.note_provider_conversation(id, one)?;
            }
            store.forget_provider_conversations(id, &gone)
        })
        .await?;
    Ok(true)
}

/// What is kept of those that are not among the `listed` goes after a while.
async fn settle_copies(daemon: &Daemon, id: InstanceId, listed: HashSet<String>) {
    let folder = daemon.paths.instance_dir(id);
    let settling =
        tokio::task::spawn_blocking(move || copies::settle(&folder, &listed, SystemTime::now()));
    if let Ok(Err(error)) = settling.await {
        tracing::warn!(instance = %id, kind = ?error.kind(), "could not look through what is kept of the conversations with agy");
    }
}

/// Whose it is, as far as that was noted.
async fn noted_as(
    daemon: &Daemon,
    id: InstanceId,
    conversation: &str,
) -> Result<Option<Provider>, ApiError> {
    let one = conversation.to_owned();
    let noted = daemon
        .store
        .call(move |store| store.provider_of_conversation(id, &one));
    noted.await
}

async fn noted(daemon: &Daemon, id: InstanceId) -> Result<Vec<ProviderConversation>, ApiError> {
    let noted = daemon
        .store
        .call(move |store| store.provider_conversations(id, AGY));
    noted.await
}
