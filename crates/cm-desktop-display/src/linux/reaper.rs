//! Everything the session started ends with it: this process adopts orphaned descendants
//! (Chromium's zygote, the keyring daemon, an app that restarted itself) and stops them all
//! at the end.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, WaitOptions};

use crate::app_spec::{is_executable_of, is_helper_command_line, is_relauncher_command_line};

/// Orphans of the app reparent to this process instead of init.
pub(crate) fn adopt_orphans() {
    if rustix::process::set_child_subreaper(Some(rustix::process::getpid())).is_err() {
        eprintln!("cm-desktop-display: cannot adopt orphaned processes");
    }
}

/// Sends `signal` to every living process below this one; false when there is none.
pub(crate) fn signal_descendants(signal: Signal) -> bool {
    let found = Processes::read().descendants();
    for pid in &found {
        if let Some(pid) = Pid::from_raw(*pid) {
            let _ = rustix::process::kill_process(pid, signal);
        }
    }
    !found.is_empty()
}

pub(crate) fn has_descendants() -> bool {
    !Processes::read().descendants().is_empty()
}

/// Whether `pid` runs below this process (a client of the display started by the session).
pub(crate) fn is_descendant(pid: i32) -> bool {
    Processes::read().descendants().contains(&pid)
}

/// Kills what is left and collects it.
pub(crate) fn kill_descendants() {
    signal_descendants(Signal::KILL);
    let deadline = Instant::now() + Duration::from_secs(1);
    while Instant::now() < deadline && has_descendants() {
        reap_all();
        std::thread::sleep(Duration::from_millis(20));
    }
    reap_all();
}

/// Collects every child that exited (this process's own and adopted orphans), with its
/// exit code when it exited rather than being killed.
pub(crate) fn reap_all() -> Vec<(i32, Option<i32>)> {
    let mut reaped = Vec::new();
    // `wait`, not `waitpid(None)`: the latter only waits for this process group, and the
    // app runs in groups of its own.
    while let Ok(Some((pid, status))) = rustix::process::wait(WaitOptions::NOHANG) {
        reaped.push((pid.as_raw_nonzero().get(), status.exit_status()));
    }
    reaped
}

/// Main processes of `program` below this one (Chromium's helpers carry a `--type=`), with
/// when they started.
pub(crate) fn main_processes(program: &Path) -> Vec<(i32, u64)> {
    let processes = Processes::read();
    processes
        .descendants()
        .into_iter()
        .filter(|pid| {
            runs(*pid, program)
                && std::fs::read(format!("/proc/{pid}/cmdline"))
                    .is_ok_and(|cmdline| !is_helper_command_line(&cmdline))
        })
        .filter_map(|pid| Some((pid, processes.all.get(&pid)?.started)))
        .collect()
}

/// Every living process below this one.
pub(crate) fn descendants() -> Vec<i32> {
    Processes::read().descendants()
}

/// Whether `program` is about to start again: Electron's relauncher waits for the old main
/// process to end, and Google Chrome's `command` is a script that ends as the program.
pub(crate) fn is_restarting(program: &Path, command: &str) -> bool {
    descendants().into_iter().any(|pid| {
        let Ok(line) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
            return false;
        };
        if runs(pid, program) {
            is_relauncher_command_line(&line)
        } else {
            // The interpreter, then the script.
            line.split(|byte| *byte == 0).nth(1) == Some(command.as_bytes())
        }
    })
}

/// Whether the process `pid` runs `program`, also when an update replaced the file since.
pub(crate) fn runs(pid: i32, program: &Path) -> bool {
    std::fs::read_link(format!("/proc/{pid}/exe")).is_ok_and(|exe| is_executable_of(&exe, program))
}

fn own_pid() -> i32 {
    rustix::process::getpid().as_raw_nonzero().get()
}

struct Process {
    parent: i32,
    is_zombie: bool,
    /// Clock ticks after boot.
    started: u64,
}

/// A snapshot of `/proc`.
struct Processes {
    all: HashMap<i32, Process>,
}

impl Processes {
    fn read() -> Self {
        let mut all = HashMap::new();
        if let Ok(entries) = std::fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let Some(pid) = entry
                    .file_name()
                    .to_str()
                    .and_then(|name| name.parse().ok())
                else {
                    continue;
                };
                if let Ok(stat) = std::fs::read_to_string(entry.path().join("stat"))
                    && let Some((parent, is_zombie, started)) = parse_stat(&stat)
                {
                    all.insert(
                        pid,
                        Process {
                            parent,
                            is_zombie,
                            started,
                        },
                    );
                }
            }
        }
        Self { all }
    }

    /// Living processes whose parent chain leads here.
    fn descendants(&self) -> Vec<i32> {
        let me = own_pid();
        self.all
            .iter()
            .filter(|(_, process)| !process.is_zombie)
            .filter(|(pid, _)| {
                let mut current = **pid;
                for _ in 0..64 {
                    match self.all.get(&current).map(|process| process.parent) {
                        Some(parent) if parent == me => return true,
                        Some(parent) if parent > 1 => current = parent,
                        _ => return false,
                    }
                }
                false
            })
            .map(|(pid, _)| *pid)
            .collect()
    }
}

/// The parent pid, whether the process is a zombie, and when it started, from
/// `/proc/<pid>/stat` (the name in parentheses may itself hold spaces and parentheses).
fn parse_stat(stat: &str) -> Option<(i32, bool, u64)> {
    let fields: Vec<&str> = stat[stat.rfind(')')? + 1..].split_whitespace().collect();
    let state = *fields.first()?;
    let parent = fields.get(1)?.parse().ok()?;
    let started = fields.get(19)?.parse().ok()?;
    Some((parent, state == "Z", started))
}
