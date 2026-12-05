//! What a command started, followed while it runs: every descendant, also those that moved to
//! a process group or session of their own, so a stop reaches them. Only processes seen as
//! descendants are signalled, and only while they are still the process that was seen. On
//! Windows `taskkill /T` and the connection's job object cover them.

#[cfg(unix)]
use cm_platform::ProcessIdentity;

use crate::ledger::ProcessMark;

/// Most descendants followed; far more than one build runs at once.
#[cfg(unix)]
const MAX_PROCESSES: usize = 512;
#[cfg(unix)]
const MAX_DEPTH: usize = 16;
/// Those outside the command's group written to its record.
#[cfg(unix)]
const MAX_RECORDED: usize = 64;

#[derive(Debug, Default)]
pub(crate) struct Tree {
    #[cfg(unix)]
    known: Vec<ProcessIdentity>,
}

#[cfg(unix)]
impl Tree {
    /// Looks again from `root` (`None` once it was reaped: its pid may belong to anyone
    /// then) and from every descendant still running, so the children of one whose parent
    /// already ended are found too. Ended ones are forgotten.
    pub(crate) fn refresh(&mut self, root: Option<u32>) {
        self.known = self.known.iter().filter_map(current).collect();
        let mut frontier: Vec<u32> = root.into_iter().collect();
        frontier.extend(self.known.iter().map(|identity| identity.pid));
        for _ in 0..MAX_DEPTH {
            let mut next = Vec::new();
            for parent in frontier {
                let Ok(children) = cm_platform::child_processes(parent) else {
                    continue;
                };
                for child in children {
                    if self.known.iter().any(|known| is_same(known, &child)) {
                        continue;
                    }
                    if self.known.len() >= MAX_PROCESSES {
                        return;
                    }
                    next.push(child.pid);
                    self.known.push(child);
                }
            }
            if next.is_empty() {
                return;
            }
            frontier = next;
        }
    }

    /// Signals each descendant that still runs, and the group it leads.
    pub(crate) fn signal(&self, is_forceful: bool) {
        use nix::sys::signal::{Signal, kill, killpg};
        use nix::unistd::Pid;

        let signal = if is_forceful {
            Signal::SIGKILL
        } else {
            Signal::SIGTERM
        };
        for identity in self.known.iter().filter_map(current) {
            let Ok(raw) = i32::try_from(identity.pid) else {
                continue;
            };
            let pid = Pid::from_raw(raw);
            if identity.process_group == identity.pid {
                let _ = killpg(pid, signal);
            }
            let _ = kill(pid, signal);
        }
    }

    pub(crate) fn is_running(&self) -> bool {
        self.known
            .iter()
            .any(|identity| current(identity).is_some())
    }

    /// Those outside the group `leader` leads, which signalling the group does not reach.
    pub(crate) fn outside(&self, leader: u32) -> Vec<ProcessMark> {
        self.known
            .iter()
            .filter(|identity| identity.process_group != leader)
            .take(MAX_RECORDED)
            .map(|identity| ProcessMark {
                pid: identity.pid,
                start_us: identity.start_time_us,
            })
            .collect()
    }
}

#[cfg(windows)]
impl Tree {
    pub(crate) fn refresh(&mut self, _root: Option<u32>) {}

    pub(crate) fn signal(&self, _is_forceful: bool) {}

    pub(crate) fn is_running(&self) -> bool {
        false
    }

    pub(crate) fn outside(&self, _leader: u32) -> Vec<ProcessMark> {
        Vec::new()
    }
}

/// The same process: pid and start time. The program may differ, as a child seen between
/// `fork` and `exec` runs another one afterwards.
#[cfg(unix)]
fn is_same(first: &ProcessIdentity, second: &ProcessIdentity) -> bool {
    first.pid == second.pid && first.start_time_us == second.start_time_us
}

/// What `seen` is now, if it still runs.
#[cfg(unix)]
fn current(seen: &ProcessIdentity) -> Option<ProcessIdentity> {
    ProcessIdentity::of(seen.pid)
        .ok()
        .flatten()
        .filter(|now| is_same(now, seen))
}

#[cfg(all(test, unix))]
#[allow(clippy::unwrap_used)]
mod tests {
    use std::process::Command;
    use std::time::Duration;

    use super::*;

    /// A grandchild in a session of its own is found, and a stop reaches it.
    #[test]
    fn follows_descendants_into_sessions_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("grandchild");
        let script = format!(
            "perl -e 'use POSIX; POSIX::setsid(); sleep 300' & echo $! > '{}'; sleep 300",
            marker.display()
        );
        let mut root =
            cm_platform::spawn_std_child(Command::new("/bin/sh").args(["-c", &script])).unwrap();
        let grandchild = wait_for(|| {
            std::fs::read_to_string(&marker)
                .ok()
                .filter(|text| text.ends_with('\n'))
                .and_then(|text| text.trim().parse::<u32>().ok())
        });
        let mut tree = Tree::default();
        wait_for(|| {
            tree.refresh(Some(root.id()));
            tree.outside(root.id())
                .iter()
                .any(|mark| mark.pid == grandchild)
                .then_some(())
        });
        assert!(
            tree.known
                .iter()
                .all(|known| known.pid != std::process::id())
        );
        tree.signal(true);
        root.kill().unwrap();
        root.wait().unwrap();
        wait_for(|| {
            tree.refresh(None);
            (!tree.is_running()).then_some(())
        });
        assert!(ProcessIdentity::of(grandchild).unwrap().is_none());
    }

    fn wait_for<T>(mut check: impl FnMut() -> Option<T>) -> T {
        for _ in 0..500 {
            if let Some(found) = check() {
                return found;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("timed out");
    }
}
