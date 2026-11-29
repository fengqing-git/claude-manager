//! The deadline of the stop an account's actor is running, shared with the account's handles:
//! a forced stop reaches it at once instead of waiting behind it in the actor's queue.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use tokio_util::sync::CancellationToken;

#[derive(Clone, Default)]
pub(super) struct RunningStop {
    deadline: Arc<Mutex<Option<CancellationToken>>>,
}

impl RunningStop {
    /// Cuts the graceful part of the running stop short; nothing when no stop runs.
    pub(super) fn force(&self) {
        if let Some(deadline) = self.lock().as_ref() {
            deadline.cancel();
        }
    }

    /// `deadline` belongs to the running stop until the returned guard is dropped.
    pub(super) fn begin(&self, deadline: CancellationToken) -> Running {
        *self.lock() = Some(deadline);
        Running { stop: self.clone() }
    }

    fn lock(&self) -> MutexGuard<'_, Option<CancellationToken>> {
        // A token or nothing: consistent even if a holder panicked.
        self.deadline.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Ends the running stop's claim on being forced from outside.
pub(super) struct Running {
    stop: RunningStop,
}

impl Drop for Running {
    fn drop(&mut self) {
        self.stop.lock().take();
    }
}
