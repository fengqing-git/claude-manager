//! Whether someone looks at the MCP list (`mcp.list`): only then are the VMs' own MCP settings
//! scanned every pass, since walking shared folders through virtio-fs is the costliest thing an
//! idle account does. A list that starts being looked at wakes every account's loop at once, so
//! the page's next poll already shows a fresh scan.

use std::sync::{Mutex, PoisonError};
use std::time::Duration;

use tokio::sync::watch;
use tokio::time::Instant;

/// How long after the list was last read it still counts as looked at. The MCP page reads it
/// every 5 seconds while it is visible.
const WATCHED_FOR: Duration = Duration::from_secs(60);

pub(super) struct VmWatch {
    read_at: Mutex<Option<Instant>>,
    /// Bumped whenever the list starts being looked at.
    started: watch::Sender<u64>,
}

impl Default for VmWatch {
    fn default() -> Self {
        Self {
            read_at: Mutex::new(None),
            started: watch::Sender::new(0),
        }
    }
}

impl VmWatch {
    /// The list was just read.
    pub(super) fn read(&self) {
        let now = Instant::now();
        let was_watched = self
            .read_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .replace(now)
            .is_some_and(|at| now.saturating_duration_since(at) < WATCHED_FOR);
        if !was_watched {
            self.started
                .send_modify(|count| *count = count.wrapping_add(1));
        }
    }

    pub(super) fn is_watched(&self) -> bool {
        self.read_at
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some_and(|at| at.elapsed() < WATCHED_FOR)
    }

    /// Changes whenever the list starts being looked at.
    pub(super) fn started(&self) -> watch::Receiver<u64> {
        self.started.subscribe()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn a_list_read_now_and_then_counts_as_one_look() {
        let watch = VmWatch::default();
        let mut started = watch.started();
        assert!(!watch.is_watched());
        watch.read();
        assert!(watch.is_watched());
        assert!(started.has_changed().unwrap());
        started.borrow_and_update();
        tokio::time::advance(Duration::from_secs(5)).await;
        watch.read();
        assert!(
            !started.has_changed().unwrap(),
            "a page polling is still the same look"
        );
        tokio::time::advance(WATCHED_FOR).await;
        assert!(!watch.is_watched());
        watch.read();
        assert!(started.has_changed().unwrap(), "a new look after a pause");
    }
}
