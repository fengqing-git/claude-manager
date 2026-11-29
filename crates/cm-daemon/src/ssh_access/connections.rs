//! The `ssh.connect` streams that are open: how many there may be, and ending an account's
//! streams when its SSH access is turned off.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::InstanceId;
use tokio_util::sync::CancellationToken;

/// An SSH client opens one stream per connection; tools that run many commands open many.
const MAX_PER_ACCOUNT: usize = 16;
const MAX_TOTAL: usize = 64;

/// Why a stream may not open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// SSH access is being turned off for the account.
    Revoked,
    TooMany,
}

#[derive(Default)]
struct Account {
    open: usize,
    /// Cancelled, and replaced, when access is turned off.
    revoked: CancellationToken,
    /// How many requests are turning access off right now.
    revoking: usize,
}

#[derive(Default)]
struct Open {
    accounts: HashMap<InstanceId, Account>,
    total: usize,
}

#[derive(Default)]
pub(crate) struct Connections {
    open: Mutex<Open>,
}

impl Connections {
    /// Counts a new stream for `instance`. The caller still has to ask the store whether the
    /// account has SSH access: asking after this is what closes the gap with [`Self::revoke`].
    pub(crate) fn admit(self: &Arc<Self>, instance: InstanceId) -> Result<Permit, Refusal> {
        let mut open = self.open();
        if open.total >= MAX_TOTAL {
            return Err(Refusal::TooMany);
        }
        let account = open.accounts.entry(instance).or_default();
        if account.revoking > 0 {
            return Err(Refusal::Revoked);
        }
        if account.open >= MAX_PER_ACCOUNT {
            return Err(Refusal::TooMany);
        }
        account.open += 1;
        let revoked = account.revoked.child_token();
        open.total += 1;
        Ok(Permit {
            connections: Arc::clone(self),
            instance,
            revoked,
        })
    }

    /// Ends the account's streams and refuses new ones until the returned guard is dropped,
    /// by when the store says the account has no SSH access.
    pub(crate) fn revoke(self: &Arc<Self>, instance: InstanceId) -> Revoking {
        let mut open = self.open();
        let account = open.accounts.entry(instance).or_default();
        account.revoking += 1;
        std::mem::take(&mut account.revoked).cancel();
        Revoking {
            connections: Arc::clone(self),
            instance,
        }
    }

    fn open(&self) -> MutexGuard<'_, Open> {
        // The counts are consistent even if a holder panicked.
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn release(&self, instance: InstanceId, change: impl FnOnce(&mut Account, &mut usize)) {
        let mut open = self.open();
        let Open { accounts, total } = &mut *open;
        if let Some(account) = accounts.get_mut(&instance) {
            change(account, total);
            if account.open == 0 && account.revoking == 0 {
                accounts.remove(&instance);
            }
        }
    }
}

/// One open stream. Dropping it gives its place back.
pub(crate) struct Permit {
    connections: Arc<Connections>,
    instance: InstanceId,
    revoked: CancellationToken,
}

impl Permit {
    /// Cancelled when the account's SSH access is turned off.
    pub(crate) fn revoked(&self) -> &CancellationToken {
        &self.revoked
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        self.connections.release(self.instance, |account, total| {
            account.open = account.open.saturating_sub(1);
            *total = total.saturating_sub(1);
        });
    }
}

/// Access being turned off for one account.
pub(crate) struct Revoking {
    connections: Arc<Connections>,
    instance: InstanceId,
}

impl Drop for Revoking {
    fn drop(&mut self) {
        self.connections.release(self.instance, |account, _| {
            account.revoking = account.revoking.saturating_sub(1);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_account_and_all_together_have_a_limit() {
        let connections = Arc::new(Connections::default());
        let first = InstanceId::generate();
        let held: Vec<Permit> = (0..MAX_PER_ACCOUNT)
            .map(|_| connections.admit(first).unwrap())
            .collect();
        assert_eq!(connections.admit(first).err(), Some(Refusal::TooMany));
        let others: Vec<Permit> = (MAX_PER_ACCOUNT..MAX_TOTAL)
            .map(|_| connections.admit(InstanceId::generate()).unwrap())
            .collect();
        assert_eq!(
            connections.admit(InstanceId::generate()).err(),
            Some(Refusal::TooMany)
        );
        drop(others);
        drop(held);
        assert!(connections.admit(first).is_ok());
        let open = connections.open();
        assert_eq!((open.total, open.accounts.len()), (0, 0));
    }

    #[test]
    fn turning_access_off_ends_streams_and_refuses_new_ones_meanwhile() {
        let connections = Arc::new(Connections::default());
        let instance = InstanceId::generate();
        let other = connections.admit(InstanceId::generate()).unwrap();
        let before = connections.admit(instance).unwrap();
        assert!(!before.revoked().is_cancelled());

        let revoking = connections.revoke(instance);
        assert!(before.revoked().is_cancelled());
        assert!(!other.revoked().is_cancelled());
        assert_eq!(connections.admit(instance).err(), Some(Refusal::Revoked));
        let again = connections.revoke(instance);
        drop(revoking);
        assert_eq!(connections.admit(instance).err(), Some(Refusal::Revoked));
        drop(again);

        // Turned on again later: new streams are not born cancelled.
        let after = connections.admit(instance).unwrap();
        assert!(!after.revoked().is_cancelled());
        drop((before, after, other));
        assert!(connections.open().accounts.is_empty());
    }
}
