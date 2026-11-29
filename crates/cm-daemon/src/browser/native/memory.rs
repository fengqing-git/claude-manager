//! The macOS browser's processes as the memory watch sees them: the main process and every
//! helper the daemon started for it.

use std::io;
use std::sync::Arc;

use cm_platform::browser_process::BrowserChild;

use super::process::Children;
use crate::browser::memory_guard::{self, Role, Sample};
use crate::browser::memory_watch::Processes;

pub(super) struct Watched {
    pub(super) main: Arc<BrowserChild>,
    pub(super) children: Arc<Children>,
}

impl Processes for Watched {
    fn sample(&mut self) -> io::Result<Vec<Sample>> {
        let mut processes = self.children.live();
        if matches!(self.main.try_wait(), Ok(None)) {
            processes.push((self.main.id(), Role::Main));
        }
        Ok(memory_guard::measure(
            processes,
            cm_platform::process_footprint,
        ))
    }

    fn kill_renderer(&mut self, pid: u32) -> io::Result<bool> {
        self.children.kill_renderer(pid)
    }
}
