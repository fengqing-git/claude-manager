//! What of a command still runs, and ending it. Only a process still the one recorded (pid and
//! start time) is signalled, with what it started, and on Unix the group such a shell leads.

use std::time::{Duration, Instant};

use cm_platform::ProcessIdentity;

use super::record::ProcessMark;

const POLL: Duration = Duration::from_millis(50);
const KILL_GRACE: Duration = Duration::from_secs(1);
const MAX_PROCESSES: usize = 512;
const MAX_DEPTH: usize = 16;

#[derive(Default)]
pub(super) struct Alive {
    /// The group the command's shell leads (Unix).
    group: Option<u32>,
    processes: Vec<ProcessIdentity>,
}

/// Whether the process `pid` is still the one that started at `start_us`.
pub(super) fn is_same(pid: u32, start_us: Option<u64>) -> bool {
    start_us.is_some() && identity(pid).map(|now| now.start_time_us) == start_us
}

impl Alive {
    /// What of the shell `pid` and of `marks` still runs. With `by_group`, also the group of a
    /// shell that already ended: only sound soon after, as its number can be taken again.
    pub(super) fn of(
        pid: u32,
        start_us: Option<u64>,
        marks: &[ProcessMark],
        by_group: bool,
    ) -> Self {
        let mut found = Self::default();
        if is_ours_to_signal(pid) {
            let now = identity(pid);
            let is_gone = now.is_none();
            let leader = now.filter(|now| Some(now.start_time_us) == start_us);
            let leads = leader
                .as_ref()
                .is_some_and(|leader| leader.process_group == pid);
            if (leads || (by_group && is_gone)) && group_exists(pid) {
                found.group = Some(pid);
            }
            found.processes.extend(leader);
        }
        found.processes.extend(
            marks
                .iter()
                .filter(|mark| is_ours_to_signal(mark.pid))
                .filter_map(|mark| {
                    identity(mark.pid).filter(|now| now.start_time_us == mark.start_us)
                }),
        );
        found.follow();
        found
    }

    /// Adds what the processes found have started.
    fn follow(&mut self) {
        let mut frontier: Vec<u32> = self.processes.iter().map(|process| process.pid).collect();
        for _ in 0..MAX_DEPTH {
            let mut next = Vec::new();
            for parent in frontier {
                let Ok(children) = cm_platform::child_processes(parent) else {
                    continue;
                };
                for child in children {
                    if self.processes.len() >= MAX_PROCESSES {
                        return;
                    }
                    let is_known = self.processes.iter().any(|known| {
                        known.pid == child.pid && known.start_time_us == child.start_time_us
                    });
                    if !is_known && is_ours_to_signal(child.pid) {
                        next.push(child.pid);
                        self.processes.push(child);
                    }
                }
            }
            if next.is_empty() {
                return;
            }
            frontier = next;
        }
    }

    /// Whether `process` is one of these: found, or in the group the shell leads.
    pub(super) fn holds(&self, process: &ProcessIdentity) -> bool {
        self.group == Some(process.process_group)
            || self.processes.iter().any(|found| {
                found.pid == process.pid && found.start_time_us == process.start_time_us
            })
    }

    pub(super) fn is_empty(&self) -> bool {
        !self.group.is_some_and(group_exists)
            && !self
                .processes
                .iter()
                .any(|process| is_same(process.pid, Some(process.start_time_us)))
    }

    /// Asks it all to stop and forces what has not after `grace`; whether it is gone. Blocks.
    #[cfg(unix)]
    pub(super) fn end(mut self, grace: Duration) -> bool {
        use nix::sys::signal::Signal;

        self.signal(Signal::SIGTERM);
        if self.wait(grace) {
            return true;
        }
        self.follow();
        self.signal(Signal::SIGKILL);
        self.wait(KILL_GRACE)
    }

    /// Ends it all at once: Windows has no polite stop for a program without a console.
    #[cfg(windows)]
    pub(super) fn end(self, _grace: Duration) -> bool {
        for process in self.processes.iter().rev() {
            if let Err(error) = cm_platform::terminate(process, Duration::ZERO) {
                tracing::debug!(pid = process.pid, %error, "could not stop a process of a host job");
            }
        }
        self.wait(KILL_GRACE)
    }

    #[cfg(unix)]
    fn signal(&self, signal: nix::sys::signal::Signal) {
        use nix::sys::signal::{kill, killpg};
        use nix::unistd::Pid;

        let raw = |pid: u32| i32::try_from(pid).ok().map(Pid::from_raw);
        if let Some(group) = self.group.and_then(raw) {
            let _ = killpg(group, signal);
        }
        for process in &self.processes {
            let Some(pid) = raw(process.pid) else {
                continue;
            };
            if is_same(process.pid, Some(process.start_time_us)) {
                if process.process_group == process.pid {
                    let _ = killpg(pid, signal);
                }
                let _ = kill(pid, signal);
            }
        }
    }

    fn wait(&self, grace: Duration) -> bool {
        let deadline = Instant::now() + grace;
        loop {
            if self.is_empty() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(POLL);
        }
    }
}

fn identity(pid: u32) -> Option<ProcessIdentity> {
    ProcessIdentity::of(pid).ok().flatten()
}

/// Never the system's first processes, this daemon or its group, whatever a record says.
fn is_ours_to_signal(pid: u32) -> bool {
    #[cfg(unix)]
    if u32::try_from(nix::unistd::getpgrp().as_raw()).is_ok_and(|own| own == pid) {
        return false;
    }
    pid > 1 && pid != std::process::id()
}

#[cfg(unix)]
fn group_exists(pid: u32) -> bool {
    i32::try_from(pid)
        .is_ok_and(|raw| nix::sys::signal::killpg(nix::unistd::Pid::from_raw(raw), None).is_ok())
}

#[cfg(windows)]
fn group_exists(_pid: u32) -> bool {
    false
}
