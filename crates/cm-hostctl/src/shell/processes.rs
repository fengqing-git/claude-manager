//! Process groups this connection started, so none outlives it unless asked to.

use std::collections::HashSet;
use std::sync::{Arc, Mutex, PoisonError};

use super::command::kill_tree;

#[derive(Clone, Default)]
pub(crate) struct Processes {
    live: Arc<Mutex<HashSet<u32>>>,
}

impl Processes {
    /// Remembers `pid` (the leader of its own group on Unix) until stopped or kept.
    pub(crate) fn track(&self, pid: u32) -> Tracked {
        self.live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(pid);
        Tracked {
            pid,
            processes: self.clone(),
            is_settled: false,
        }
    }

    /// Stops everything still remembered; the connection is ending.
    pub(crate) fn stop_all(&self) {
        let live: Vec<u32> = self
            .live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain()
            .collect();
        for pid in live {
            kill_tree(pid, true);
        }
    }

    fn forget(&self, pid: u32) {
        self.live
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&pid);
    }
}

/// A started process group. Dropped without [`Tracked::keep`] or [`Tracked::release`] (a
/// cancelled call, a timeout), it is stopped at once.
pub(crate) struct Tracked {
    pid: u32,
    processes: Processes,
    is_settled: bool,
}

impl Tracked {
    /// The command finished; whatever it left running in its group stops with the connection.
    pub(crate) fn keep(mut self) {
        self.is_settled = true;
    }

    /// Nothing of it is left to stop.
    pub(crate) fn release(mut self) {
        self.is_settled = true;
        self.processes.forget(self.pid);
    }
}

impl Drop for Tracked {
    fn drop(&mut self) {
        if !self.is_settled {
            kill_tree(self.pid, true);
            self.processes.forget(self.pid);
        }
    }
}
