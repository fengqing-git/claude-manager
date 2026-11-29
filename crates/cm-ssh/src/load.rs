//! How busy a connection is: open channels and when it was last used, for the pool.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug)]
pub(crate) struct Load {
    channels: AtomicUsize,
    epoch: Instant,
    /// Milliseconds after `epoch` when a channel last opened or closed.
    last_active: AtomicU64,
}

impl Load {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            channels: AtomicUsize::new(0),
            epoch: Instant::now(),
            last_active: AtomicU64::new(0),
        })
    }

    pub(crate) fn channels(&self) -> usize {
        self.channels.load(Ordering::Acquire)
    }

    /// How long nothing has opened or closed a channel.
    pub(crate) fn idle_for(&self) -> Duration {
        let last = Duration::from_millis(self.last_active.load(Ordering::Acquire));
        self.epoch.elapsed().saturating_sub(last)
    }

    pub(crate) fn touch(&self) {
        let now = u64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last_active.store(now, Ordering::Release);
    }
}

/// Counts one open channel until dropped.
#[derive(Debug)]
pub(crate) struct ChannelGuard(Arc<Load>);

impl ChannelGuard {
    pub(crate) fn new(load: &Arc<Load>) -> Self {
        load.channels.fetch_add(1, Ordering::AcqRel);
        load.touch();
        Self(Arc::clone(load))
    }
}

impl Drop for ChannelGuard {
    fn drop(&mut self) {
        self.0.channels.fetch_sub(1, Ordering::AcqRel);
        self.0.touch();
    }
}
