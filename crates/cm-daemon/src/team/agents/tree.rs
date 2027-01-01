//! What an agent started, as seen while it runs: every descendant, also those in a process
//! group or session of their own (Codex runs each command in a group of its own), so a stop
//! reaches them. Only processes seen as descendants are ever signalled, and only while they
//! are still the process that was seen. On Windows the agent's job holds them all instead.

use cm_platform::ProcessIdentity;
use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::Pid;

/// Most descendants followed; more than any agent runs at once.
const MAX_PROCESSES: usize = 512;
const MAX_DEPTH: usize = 16;

#[derive(Debug, Default)]
pub(super) struct Tree {
    known: Vec<ProcessIdentity>,
}

impl Tree {
    /// Looks again from `root` (`None` once it was reaped: its pid may belong to anyone
    /// then) and from every descendant still running, so the children of one whose parent
    /// already ended are found too. Ended ones are forgotten.
    pub(super) fn refresh(&mut self, root: Option<u32>) {
        self.known.retain(is_running);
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

    /// Signals each descendant that still runs, and the group it leads; returns how many.
    pub(super) fn signal(&self, signal: Signal) -> usize {
        let mut signalled = 0;
        for identity in self.known.iter().filter(|identity| is_running(identity)) {
            let Ok(raw) = i32::try_from(identity.pid) else {
                continue;
            };
            let pid = Pid::from_raw(raw);
            if identity.process_group == identity.pid {
                let _ = killpg(pid, signal);
            }
            let _ = kill(pid, signal);
            signalled += 1;
        }
        signalled
    }
}

/// The same process: pid and start time. The program may differ, as a child that was seen
/// between `fork` and `exec` runs another one afterwards.
fn is_same(first: &ProcessIdentity, second: &ProcessIdentity) -> bool {
    first.pid == second.pid && first.start_time_us == second.start_time_us
}

fn is_running(identity: &ProcessIdentity) -> bool {
    matches!(ProcessIdentity::of(identity.pid), Ok(Some(current)) if is_same(&current, identity))
}

#[cfg(test)]
mod tests {
    use std::process::Command;
    use std::time::Duration;

    use super::*;

    /// A grandchild in a session of its own is found through its parent, signalled, and
    /// only it: the test's own process is never a descendant of the root.
    #[test]
    fn finds_and_ends_descendants_in_sessions_of_their_own() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("grandchild");
        let script = format!(
            "perl -e 'use POSIX; POSIX::setsid(); sleep 300' & echo $! > '{}'; sleep 300",
            marker.display()
        );
        let mut root =
            cm_platform::spawn_std_child(Command::new("/bin/sh").args(["-c", &script])).unwrap();
        for _ in 0..200 {
            if std::fs::read_to_string(&marker).is_ok_and(|text| text.ends_with('\n')) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let grandchild: u32 = std::fs::read_to_string(&marker)
            .unwrap()
            .trim()
            .parse()
            .unwrap();
        let mut tree = Tree::default();
        for _ in 0..200 {
            tree.refresh(Some(root.id()));
            let found = tree
                .known
                .iter()
                .find(|known| known.pid == grandchild)
                .cloned();
            if found.is_some_and(|found| found.process_group == grandchild) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            tree.known.iter().any(|known| known.pid == grandchild),
            "{:?}",
            tree.known
        );
        assert!(
            tree.known
                .iter()
                .all(|known| known.pid != std::process::id())
        );
        assert!(tree.signal(Signal::SIGKILL) >= 2, "the sleep and the perl");
        root.kill().unwrap();
        root.wait().unwrap();
        // Each ends when its turn on the processor comes, in any order.
        for _ in 0..200 {
            tree.refresh(None);
            if tree.known.is_empty() && ProcessIdentity::of(grandchild).unwrap().is_none() {
                assert_eq!(tree.signal(Signal::SIGKILL), 0);
                return;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        panic!("survived: {:?}", tree.known);
    }
}
