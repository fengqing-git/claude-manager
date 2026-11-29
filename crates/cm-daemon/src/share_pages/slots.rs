//! Turns for reading, packing and uploading a page, the work that holds a page in memory: one
//! page at a time per account and a few across accounts. A call waits a while for its turn and
//! then tells Claude to try again, so one account cannot keep the others waiting without end.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_model::InstanceId;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use super::messages;

pub(crate) struct Slots {
    accounts: Mutex<HashMap<InstanceId, Arc<Semaphore>>>,
    shared: Arc<Semaphore>,
    wait: Duration,
}

/// A page's turn, held until it is uploaded or refused, wherever that work runs.
#[derive(Debug)]
pub(crate) struct Slot {
    _account: OwnedSemaphorePermit,
    _shared: OwnedSemaphorePermit,
}

impl Slots {
    /// `at_once` pages across accounts; a call waits at most `wait` for its turn.
    pub(crate) fn new(at_once: usize, wait: Duration) -> Self {
        Self {
            accounts: Mutex::default(),
            shared: Arc::new(Semaphore::new(at_once)),
            wait,
        }
    }

    /// `instance`'s turn: its own first, so a second page of one account never holds a turn
    /// another account could use.
    pub(crate) async fn take(&self, instance: InstanceId) -> Result<Slot, String> {
        let account = Arc::clone(
            self.accounts
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .entry(instance)
                .or_insert_with(|| Arc::new(Semaphore::new(1))),
        );
        let taking = async {
            let account = account.acquire_owned().await?;
            let shared = Arc::clone(&self.shared).acquire_owned().await?;
            Ok::<_, tokio::sync::AcquireError>(Slot {
                _account: account,
                _shared: shared,
            })
        };
        match tokio::time::timeout(self.wait, taking).await {
            Ok(Ok(slot)) => Ok(slot),
            Ok(Err(_)) => Err("Claude Manager is stopping".to_owned()),
            Err(_) => Err(messages::BUSY.to_owned()),
        }
    }

    /// Calls holding or waiting for `instance`'s turn.
    #[cfg(test)]
    pub(crate) fn users(&self, instance: InstanceId) -> usize {
        self.accounts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&instance)
            .map_or(0, |account| Arc::strong_count(account) - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WAIT: Duration = Duration::from_secs(20);

    #[tokio::test(start_paused = true)]
    async fn one_page_per_account_and_two_in_all_each_waiting_a_while() {
        let slots = Arc::new(Slots::new(2, WAIT));
        let [first, second, third] = [(); 3].map(|()| InstanceId::generate());
        let held = slots.take(first).await.unwrap();

        let started = tokio::time::Instant::now();
        assert_eq!(slots.take(first).await.unwrap_err(), messages::BUSY);
        assert!(started.elapsed() >= WAIT, "waits, then gives up");

        let other = slots.take(second).await.unwrap();
        assert_eq!(slots.take(third).await.unwrap_err(), messages::BUSY);

        // A turn given back within the wait goes to the one waiting.
        let waiting = tokio::spawn({
            let slots = Arc::clone(&slots);
            async move { slots.take(third).await }
        });
        tokio::time::sleep(WAIT / 2).await;
        drop(other);
        assert!(waiting.await.unwrap().is_ok());

        // An account waiting for its own turn holds no shared one.
        let again = tokio::spawn({
            let slots = Arc::clone(&slots);
            async move { slots.take(first).await }
        });
        tokio::task::yield_now().await;
        assert!(slots.take(second).await.is_ok());
        drop(held);
        assert!(again.await.unwrap().is_ok());
    }
}
