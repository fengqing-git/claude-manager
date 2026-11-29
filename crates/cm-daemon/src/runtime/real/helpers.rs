//! Records of the VM helper processes this daemon started, in `run/pids/`, so a daemon that
//! starts after a crash can stop any that outlived it. The helpers already stop on their own
//! when the daemon goes away; this is the second line of defense.
//!
//! cm-vm does not say which process a launch started, so the records follow the daemon's
//! child processes that run the helper program.

use std::collections::HashSet;
#[cfg(target_os = "macos")]
use std::path::Path;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use cm_platform::child_processes;

use crate::children::ChildRegistry;
use crate::errors::Chain;

pub(crate) struct HelperRecords {
    children: ChildRegistry,
    helper: PathBuf,
    recorded: Mutex<HashSet<u32>>,
}

impl HelperRecords {
    #[cfg(target_os = "macos")]
    pub(crate) fn new(children: ChildRegistry, helper: &Path) -> Self {
        Self {
            children,
            helper: std::fs::canonicalize(helper).unwrap_or_else(|_| helper.to_owned()),
            recorded: Mutex::new(HashSet::new()),
        }
    }

    pub(crate) fn reconcile_soon(self: &Arc<Self>) {
        let records = Arc::clone(self);
        tokio::task::spawn_blocking(move || records.reconcile());
    }

    /// Records helpers that started and forgets those that exited. Blocking.
    fn reconcile(&self) {
        let live: HashSet<u32> = match child_processes(std::process::id()) {
            Ok(children) => children
                .into_iter()
                .filter(|child| child.executable == self.helper)
                .map(|child| child.pid)
                .collect(),
            Err(error) => {
                tracing::warn!(error = %Chain(&error), "could not list the VM helpers");
                return;
            }
        };
        let mut recorded = self.recorded.lock().unwrap_or_else(PoisonError::into_inner);
        for pid in live.difference(&recorded) {
            self.children.record(*pid);
        }
        for pid in recorded.difference(&live) {
            self.children.forget(*pid);
        }
        *recorded = live;
    }
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn follows_the_helpers_among_the_children() {
        let dir = tempfile::TempDir::new().unwrap();
        let records = HelperRecords::new(
            ChildRegistry::new(dir.path().to_owned()),
            Path::new("/bin/sleep"),
        );
        let mut helper =
            cm_platform::spawn_std_child(Command::new("/bin/sleep").arg("30")).unwrap();
        let mut other = cm_platform::spawn_std_child(&mut Command::new("/bin/cat")).unwrap();
        records.reconcile();
        let record = dir.path().join(format!("{}.json", helper.id()));
        assert!(record.exists());
        assert!(!dir.path().join(format!("{}.json", other.id())).exists());

        helper.kill().unwrap();
        helper.wait().unwrap();
        records.reconcile();
        assert!(!record.exists());
        other.kill().unwrap();
        other.wait().unwrap();
    }
}
