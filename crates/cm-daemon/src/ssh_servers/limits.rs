//! How much one account's Claude may have going at once on all servers together.

use std::sync::Arc;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

pub(crate) const MAX_CALLS: usize = 8;
pub(crate) const MAX_JOBS: usize = 16;
pub(crate) const MAX_TRANSFERS: usize = 4;
pub(crate) const MAX_FORWARDS: usize = 16;

pub(crate) struct Account {
    calls: Arc<Semaphore>,
    jobs: Arc<Semaphore>,
    transfers: Arc<Semaphore>,
    forwards: Arc<Semaphore>,
}

impl Default for Account {
    fn default() -> Self {
        Self {
            calls: Arc::new(Semaphore::new(MAX_CALLS)),
            jobs: Arc::new(Semaphore::new(MAX_JOBS)),
            transfers: Arc::new(Semaphore::new(MAX_TRANSFERS)),
            forwards: Arc::new(Semaphore::new(MAX_FORWARDS)),
        }
    }
}

impl Account {
    pub(crate) fn call(&self) -> Result<OwnedSemaphorePermit, String> {
        take(&self.calls).ok_or_else(|| {
            format!("this account already has {MAX_CALLS} SSH tool calls running; wait for one to finish")
        })
    }

    pub(crate) fn job(&self) -> Result<OwnedSemaphorePermit, String> {
        take(&self.jobs).ok_or_else(|| {
            format!("this account already runs {MAX_JOBS} background jobs; wait for one to end or signal it")
        })
    }

    pub(crate) fn transfer(&self) -> Result<OwnedSemaphorePermit, String> {
        take(&self.transfers).ok_or_else(|| {
            format!("this account already runs {MAX_TRANSFERS} transfers; wait for one with transfer_wait")
        })
    }

    pub(crate) fn forward(&self) -> Result<OwnedSemaphorePermit, String> {
        take(&self.forwards).ok_or_else(|| {
            format!("this account already has {MAX_FORWARDS} forwarded ports; close one with forward_close")
        })
    }
}

fn take(semaphore: &Arc<Semaphore>) -> Option<OwnedSemaphorePermit> {
    Arc::clone(semaphore).try_acquire_owned().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_kind_has_its_own_cap() {
        let account = Account::default();
        let transfers: Vec<_> = (0..MAX_TRANSFERS)
            .map(|_| account.transfer().unwrap())
            .collect();
        assert!(account.transfer().unwrap_err().contains("4 transfers"));
        assert!(account.job().is_ok(), "jobs are counted apart");
        drop(transfers);
        assert!(account.transfer().is_ok());
        let calls: Vec<_> = (0..MAX_CALLS).map(|_| account.call().unwrap()).collect();
        assert!(account.call().is_err());
        drop(calls);
    }
}
