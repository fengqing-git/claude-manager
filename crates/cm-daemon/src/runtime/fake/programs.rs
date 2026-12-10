//! The programs each simulated account runs on the Mac, so that its stop ends them as a Linux
//! that stops ends its own: [`super::FakeAccount::stop`] returns once every one of them exited
//! and was collected, never with one still running.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cm_model::InstanceId;
use tokio_util::sync::{CancellationToken, DropGuard};

/// A session's program: how it is ended, and whether it did.
struct Running {
    terminate: CancellationToken,
    ended: CancellationToken,
}

#[derive(Default)]
pub(super) struct Programs {
    running: Mutex<HashMap<InstanceId, Vec<Running>>>,
}

impl Programs {
    /// Counts the program `terminate` ends among `account`'s until the guard returned is
    /// dropped: once that program exited and was collected, or when it never started.
    pub(super) fn add(&self, account: InstanceId, terminate: CancellationToken) -> DropGuard {
        let ended = CancellationToken::new();
        let mut running = self.lock();
        let programs = running.entry(account).or_default();
        programs.retain(|program| !program.ended.is_cancelled());
        programs.push(Running {
            terminate,
            ended: ended.clone(),
        });
        ended.drop_guard()
    }

    /// Ends every program of `account`; each token returned is cancelled once its program ended.
    pub(super) fn end(&self, account: InstanceId) -> Vec<CancellationToken> {
        let programs = self.lock().remove(&account).unwrap_or_default();
        programs
            .into_iter()
            .map(|program| {
                program.terminate.cancel();
                program.ended
            })
            .collect()
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<InstanceId, Vec<Running>>> {
        // The lists stay consistent even if a holder panicked.
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Completes once every program [`Programs::end`] ended has.
pub(super) async fn all_ended(ended: Vec<CancellationToken>) {
    for program in ended {
        program.cancelled().await;
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    #[tokio::test]
    async fn an_accounts_end_ends_its_programs_and_waits_for_them() {
        let programs = Programs::default();
        let (work, other) = (InstanceId::generate(), InstanceId::generate());
        let terminate = CancellationToken::new();
        let running = programs.add(work, terminate.clone());
        let elsewhere = CancellationToken::new();
        let _kept = programs.add(other, elsewhere.clone());

        let ended = programs.end(work);
        assert!(terminate.is_cancelled() && !elsewhere.is_cancelled());
        let waiting = tokio::spawn(all_ended(ended));
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "its program still runs");
        drop(running);
        tokio::time::timeout(Duration::from_secs(5), waiting)
            .await
            .unwrap()
            .unwrap();
        assert!(programs.end(work).is_empty(), "nothing left to end");
    }

    #[tokio::test]
    async fn programs_that_ended_are_not_waited_for() {
        let programs = Programs::default();
        let work = InstanceId::generate();
        drop(programs.add(work, CancellationToken::new()));
        let _running = programs.add(work, CancellationToken::new());
        assert_eq!(programs.end(work).len(), 1);
    }
}
