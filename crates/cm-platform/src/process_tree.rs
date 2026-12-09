//! Everything a child of this process started in turn, followed while it runs: also what moved to
//! a session or group of its own, which ending the child's group does not reach. Only what was
//! seen is signalled, and only while it is still the process seen (number and start time). On
//! Windows a child's job object covers this.
#![allow(unsafe_code)]

use std::mem::size_of;

use nix::sys::signal::{Signal, kill, killpg};
use nix::unistd::{Pid, getpgrp};
use serde::{Deserialize, Serialize};

use crate::process::{ZOMBIE, bsd_info, child_pids, start_time_us};

/// `PROC_PGRP_ONLY` from `<sys/proc_info.h>`: the processes of the group given.
const PROC_PGRP_ONLY: u32 = 2;
/// Most processes followed; far more than one command runs at once.
const MAX_PROCESSES: usize = 512;
/// Most times it is all frozen and looked at again before it is killed.
const FREEZE_ROUNDS: usize = 8;

/// A process as it can be told again later: its number alone is reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessMark {
    pub pid: u32,
    /// Microseconds since the Unix epoch.
    pub start_us: u64,
}

impl ProcessMark {
    /// The live process `pid`.
    pub fn of(pid: u32) -> Option<Self> {
        live(pid).map(|found| found.mark)
    }

    pub fn is_running(self) -> bool {
        Self::of(self.pid) == Some(self)
    }
}

struct Live {
    mark: ProcessMark,
    group: u32,
}

fn live(pid: u32) -> Option<Live> {
    let info = bsd_info(libc::c_int::try_from(pid).ok()?)
        .ok()
        .flatten()
        .filter(|info| info.pbi_status != ZOMBIE)?;
    Some(Live {
        mark: ProcessMark {
            pid,
            start_us: start_time_us(&info),
        },
        group: info.pbi_pgid,
    })
}

#[derive(Debug, Default)]
pub struct ProcessTree {
    /// The child itself, when it leads a group of its own: what is in that group is its too.
    leader: Option<ProcessMark>,
    seen: Vec<ProcessMark>,
}

impl ProcessTree {
    /// Follows `child`, a child of this process that has not been waited for.
    pub fn of(child: u32) -> Self {
        let found = live(child);
        let leader = found
            .as_ref()
            .filter(|found| found.group == child)
            .map(|found| found.mark);
        Self::noted(leader, found.map(|found| found.mark))
    }

    /// What was noted before as [`Self::leader`] and [`Self::marks`]. What ended since, or whose
    /// number another process took, is left out.
    pub fn noted(
        leader: Option<ProcessMark>,
        marks: impl IntoIterator<Item = ProcessMark>,
    ) -> Self {
        let mut tree = Self {
            leader,
            seen: Vec::new(),
        };
        for mark in marks {
            tree.add(mark);
        }
        tree
    }

    pub fn leader(&self) -> Option<ProcessMark> {
        self.leader
    }

    /// What was seen and still ran at the latest look.
    pub fn marks(&self) -> &[ProcessMark] {
        &self.seen
    }

    /// Looks again from everything seen that still runs, and in the leader's group while the
    /// leader runs; whether more was found.
    pub fn follow(&mut self) -> bool {
        self.seen.retain(|mark| mark.is_running());
        let mut has_found = false;
        if let Some(leader) = self.leader.filter(|leader| leader.is_running()) {
            for pid in group_pids(leader.pid) {
                has_found |= ProcessMark::of(pid).is_some_and(|mark| self.add(mark));
            }
        }
        let mut next = 0;
        while let Some(parent) = self.seen.get(next).copied() {
            next += 1;
            for pid in child_pids(parent.pid).unwrap_or_default() {
                has_found |= ProcessMark::of(pid).is_some_and(|mark| self.add(mark));
            }
        }
        has_found
    }

    /// Kills all of it, and the leader's group. It is frozen first, so that nothing starts more
    /// past the last look.
    pub fn kill(&mut self) {
        let group = self.own_group();
        for _ in 0..FREEZE_ROUNDS {
            self.signal(group, Signal::SIGSTOP);
            if !self.follow() {
                break;
            }
        }
        self.signal(group, Signal::SIGKILL);
    }

    fn add(&mut self, mark: ProcessMark) -> bool {
        let is_new = self.seen.len() < MAX_PROCESSES
            && may_signal(mark.pid)
            && !self.seen.contains(&mark)
            && mark.is_running();
        if is_new {
            self.seen.push(mark);
        }
        is_new
    }

    /// The leader's group, only while the leader or something seen is in it: otherwise its
    /// number may be another group's by now.
    fn own_group(&self) -> Option<u32> {
        let leader = self.leader?;
        let is_in_it = |mark: &ProcessMark| {
            live(mark.pid).is_some_and(|found| found.mark == *mark && found.group == leader.pid)
        };
        (is_in_it(&leader) || self.seen.iter().any(is_in_it))
            .then_some(leader.pid)
            .filter(|group| may_signal(*group))
    }

    fn signal(&self, group: Option<u32>, signal: Signal) {
        if let Some(group) = group.and_then(raw) {
            let _ = killpg(group, signal);
        }
        for mark in &self.seen {
            let Some(found) = live(mark.pid).filter(|found| found.mark == *mark) else {
                continue;
            };
            let Some(pid) = raw(mark.pid) else {
                continue;
            };
            // A group it leads goes with it.
            if found.group == mark.pid {
                let _ = killpg(pid, signal);
            }
            let _ = kill(pid, signal);
        }
    }
}

/// Never the system's first processes, this process or its group, whatever was noted.
fn may_signal(pid: u32) -> bool {
    pid > 1
        && pid != std::process::id()
        && u32::try_from(getpgrp().as_raw()).is_ok_and(|own| own != pid)
}

fn raw(pid: u32) -> Option<Pid> {
    i32::try_from(pid).ok().map(Pid::from_raw)
}

fn group_pids(group: u32) -> Vec<u32> {
    let mut pids: Vec<libc::pid_t> = vec![0; MAX_PROCESSES];
    let Ok(size) = libc::c_int::try_from(pids.len() * size_of::<libc::pid_t>()) else {
        return Vec::new();
    };
    // SAFETY: the buffer is valid for `size` bytes and proc_listpids writes at most that many;
    // it returns how many bytes it wrote.
    let written =
        unsafe { libc::proc_listpids(PROC_PGRP_ONLY, group, pids.as_mut_ptr().cast(), size) };
    let count = usize::try_from(written).unwrap_or(0) / size_of::<libc::pid_t>();
    pids.truncate(count);
    pids.into_iter()
        .filter_map(|pid| u32::try_from(pid).ok())
        .filter(|pid| *pid > 0)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::os::unix::process::CommandExt;
    use std::path::Path;
    use std::process::{Child, Command};
    use std::time::Duration;

    use super::*;
    use crate::{ProcessIdentity, spawn_std_child};

    fn shell(script: &str) -> Child {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", script]).process_group(0);
        spawn_std_child(&mut command).unwrap()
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

    /// A process of the tree that left the leader's group.
    fn away(tree: &mut ProcessTree, leader: u32) -> Option<ProcessMark> {
        tree.follow();
        tree.marks().iter().copied().find(|mark| {
            ProcessIdentity::of(mark.pid)
                .ok()
                .flatten()
                .is_some_and(|found| {
                    found.process_group != leader && found.executable.ends_with(Path::new("perl"))
                })
        })
    }

    #[test]
    fn follows_into_other_sessions_and_kills_even_after_the_parent_ended() {
        let mut root = shell(
            "(/usr/bin/perl -MPOSIX -e 'POSIX::setsid(); sleep 30' >/dev/null 2>&1 & sleep 0.5) ; \
             sleep 30",
        );
        let mut tree = ProcessTree::of(root.id());
        assert_eq!(tree.leader(), ProcessMark::of(root.id()));
        let gone_on = wait_for(|| away(&mut tree, root.id()));
        // Its parent, the subshell, ends; it stays known.
        std::thread::sleep(Duration::from_millis(700));
        tree.follow();
        assert!(tree.marks().contains(&gone_on));

        tree.kill();
        root.wait().unwrap();
        wait_for(|| (!gone_on.is_running()).then_some(()));
    }

    #[test]
    fn what_was_noted_is_only_signalled_while_it_is_the_same_process() {
        let mut sleeper = shell("sleep 30");
        let mark = ProcessMark::of(sleeper.id()).unwrap();
        let other = ProcessMark {
            start_us: mark.start_us - 1,
            ..mark
        };
        let mut tree = ProcessTree::noted(Some(other), [other]);
        assert!(tree.marks().is_empty());
        tree.kill();
        std::thread::sleep(Duration::from_millis(200));
        assert!(sleeper.try_wait().unwrap().is_none(), "left alone");

        ProcessTree::noted(Some(mark), [mark]).kill();
        sleeper.wait().unwrap();
    }
}
