//! Keeping an account's Linux stopped while its disk goes to another place.
//!
//! An app or a terminal that opens starts Linux by itself, after waiting for a stop to end. A
//! start that began while the disk still had its old place would go on writing there.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::disk_location::DiskLocation;
use crate::error::{InstanceError, Result};
use crate::runtime::Inner;

/// While this is there Linux neither starts nor is made, whoever asks for it.
#[must_use = "Linux may start again once this is dropped"]
pub struct KeptStopped(Arc<Inner>);

impl KeptStopped {
    /// Why nothing starts meanwhile. The daemon says the same, and it and phones know it by these
    /// words: they never change.
    pub const REASON: &'static str = "the account's Linux disk is being moved";

    pub(crate) async fn new(inner: &Arc<Inner>) -> Result<Self> {
        let busy = InstanceError::Busy("stop Linux before moving its disk");
        if !inner.state.borrow().is_startable() {
            return Err(busy);
        }
        // An export and the clean-up after a stop hold it while Linux already counts as stopped.
        let _lifecycle = inner.lifecycle.lock().await;
        let mut is_kept = false;
        // Under the state's lock, as a boot and a creation look at it when they leave "stopped".
        inner.state.send_if_modified(|state| {
            is_kept = state.is_startable() && !inner.is_kept_stopped.swap(true, Ordering::AcqRel);
            false
        });
        if is_kept {
            Ok(Self(Arc::clone(inner)))
        } else {
            Err(busy)
        }
    }

    /// Where Linux starts from once this is dropped, `None` for the data folder; no file moves.
    pub fn set_disk_location(&self, location: Option<DiskLocation>) {
        let mut dir = self.0.dir.lock();
        *dir = dir.clone().at(location);
    }
}

impl Drop for KeptStopped {
    fn drop(&mut self) {
        self.0.is_kept_stopped.store(false, Ordering::Release);
    }
}

/// What a start or a creation answers meanwhile.
pub(crate) fn refusal() -> InstanceError {
    InstanceError::Busy(KeptStopped::REASON)
}
