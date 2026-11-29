//! Linux's side of SSH access: the marked line of the user's `authorized_keys` that accepts
//! the account's key. Brought in line whenever access changes and each time Linux comes up,
//! which also clears a line that came along with a copied disk.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode, InstanceState};

use super::Written;
use crate::daemon::Daemon;
use crate::errors::Chain;
use crate::runtime::Account;
use crate::store_handle::StoreHandle;

#[derive(Default)]
pub(super) struct Guests {
    accounts: Mutex<HashMap<InstanceId, Guest>>,
}

#[derive(Default)]
struct Guest {
    /// Linux's helper must not run twice at once for an account.
    one_at_a_time: Arc<tokio::sync::Mutex<()>>,
    /// The start of Linux whose keys were last brought in line.
    settled: Option<u64>,
    /// Why Linux last refused the key of an account with SSH access.
    problem: Option<ApiError>,
}

impl Guests {
    pub(super) fn problem(&self, instance: InstanceId) -> Option<ApiError> {
        self.with(instance, |guest| guest.problem.clone())
    }

    pub(super) fn forget(&self, instance: InstanceId) {
        self.accounts().remove(&instance);
    }

    /// Whether the keys were brought in line for the start of Linux numbered `generation`.
    fn is_settled(&self, instance: InstanceId, generation: Option<u64>) -> bool {
        generation.is_some() && self.with(instance, |guest| guest.settled) == generation
    }

    fn with<T>(&self, instance: InstanceId, read: impl FnOnce(&mut Guest) -> T) -> T {
        read(self.accounts().entry(instance).or_default())
    }

    fn accounts(&self) -> std::sync::MutexGuard<'_, HashMap<InstanceId, Guest>> {
        self.accounts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Makes Linux accept exactly the key the account's section was written with, or none when
/// the account has no SSH access. Does nothing while Linux is not running: its next start
/// comes back here.
pub(super) async fn reconcile(daemon: &Daemon, instance: InstanceId) {
    settle(daemon, instance, None).await;
}

/// The same, unless it was already done for the start of Linux numbered `generation`. A
/// connection waits for this, so the first one after a start is not turned away.
pub(crate) async fn reconcile_once(daemon: &Daemon, instance: InstanceId, generation: u64) {
    settle(daemon, instance, Some(generation)).await;
}

async fn settle(daemon: &Daemon, instance: InstanceId, unless_settled: Option<u64>) {
    let ssh = &daemon.ssh;
    if ssh.guests.is_settled(instance, unless_settled) {
        return;
    }
    let Some(handle) = daemon.instances.get(instance) else {
        return;
    };
    let is_running = handle.with_status(|status| matches!(status.state, InstanceState::Running));
    let Some(account) = handle.account().filter(|_| is_running).cloned() else {
        return;
    };
    let change = Change {
        guests: Arc::clone(&ssh.guests),
        written: Arc::clone(&ssh.written),
        store: daemon.store.clone(),
        account,
        instance,
        unless_settled,
    };
    // On a task of its own: once Linux's helper has started it runs to its end, and the
    // next change has to wait for it even when whoever asked for this one stopped waiting.
    if let Err(error) = tokio::spawn(change.apply()).await {
        tracing::warn!(%instance, error = %Chain(&error), "changing the SSH keys in Linux was cut short");
    }
}

/// One pass over an account's keys in Linux, with everything it needs to finish on its own.
struct Change {
    guests: Arc<Guests>,
    written: Arc<Mutex<Written>>,
    store: StoreHandle,
    account: Account,
    instance: InstanceId,
    unless_settled: Option<u64>,
}

impl Change {
    async fn apply(self) {
        let Self {
            guests,
            written,
            store,
            account,
            instance,
            unless_settled,
        } = self;
        let lock = guests.with(instance, |guest| Arc::clone(&guest.one_at_a_time));
        let _one_at_a_time = lock.lock().await;
        if guests.is_settled(instance, unless_settled) {
            return;
        }
        let generation = account.tcp_generation();
        // Read only now, under the lock: whichever change comes last is also applied last.
        let is_enabled = match store
            .call(move |store| store.is_ssh_access_enabled(instance))
            .await
        {
            Ok(is_enabled) => is_enabled,
            Err(error) => {
                tracing::warn!(%instance, code = %error.code, "cannot tell whether an account has SSH access; taking its key out of Linux");
                false
            }
        };
        let key = written
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .keys
            .get(&instance)
            .cloned();
        let keys: Vec<String> = key.filter(|_| is_enabled).into_iter().collect();
        let problem = match account.set_local_ssh_keys(&keys).await {
            Ok(()) => {
                tracing::debug!(%instance, keys = keys.len(), "brought the SSH keys in Linux in line");
                None
            }
            // It stopped meanwhile.
            Err(error) if error.code == ErrorCode::InstanceNotRunning => return,
            Err(error) => {
                tracing::warn!(%instance, code = %error.code, "could not change the SSH keys in Linux");
                Some(error)
            }
        };
        guests.with(instance, |guest| {
            // Also after a failure: one that lasts would otherwise hold up every connection.
            guest.settled = generation;
            guest.problem = problem.filter(|_| is_enabled);
        });
    }
}
