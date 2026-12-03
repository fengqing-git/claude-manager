//! Stops a main process of the app that a restart left behind (see `instances`).

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use rustix::process::{Pid, Signal};
use wayland_server::Resource;

use crate::instances::{Instance, LINGER, TERM_GRACE, stale};
use crate::linux::reaper;
use crate::linux::state::State;

const CHECK_EVERY: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(crate) struct Lingering {
    windowless_since: HashMap<i32, Instant>,
    terminating: HashMap<i32, Instant>,
}

impl State {
    pub fn watch_instances(&mut self) {
        let armed = self.loop_handle.insert_source(
            Timer::from_duration(CHECK_EVERY),
            |_, _, state: &mut State| {
                state.check_instances();
                TimeoutAction::ToDuration(CHECK_EVERY)
            },
        );
        if armed.is_err() {
            eprintln!("cm-desktop-display: cannot watch for left-behind app processes");
        }
    }

    fn check_instances(&mut self) {
        let Some(program) = self.app.program.clone() else {
            return;
        };
        let mains = reaper::main_processes(&program, self.app.kind);
        let alive: HashSet<i32> = mains.iter().map(|(pid, _)| *pid).collect();
        let lingering = &mut self.lingering;
        lingering.terminating.retain(|pid, _| alive.contains(pid));
        if mains.len() < 2 {
            lingering.windowless_since.clear();
            return;
        }
        let shown = self.pids_with_windows();
        let now = Instant::now();
        let lingering = &mut self.lingering;
        lingering
            .windowless_since
            .retain(|pid, _| alive.contains(pid));
        let instances: Vec<Instance> = mains
            .iter()
            .map(|(pid, started)| {
                let windowless_since = if shown.contains(pid) {
                    lingering.windowless_since.remove(pid);
                    None
                } else {
                    Some(*lingering.windowless_since.entry(*pid).or_insert(now))
                };
                Instance {
                    pid: *pid,
                    started: *started,
                    windowless_since,
                }
            })
            .collect();
        for pid in stale(&instances, now, LINGER) {
            let Some(target) = Pid::from_raw(pid) else {
                continue;
            };
            match lingering.terminating.get(&pid) {
                None => {
                    eprintln!("cm-desktop-display: stopping an app process a restart left behind");
                    let _ = rustix::process::kill_process(target, Signal::TERM);
                    lingering.terminating.insert(pid, now);
                }
                Some(since) if now.saturating_duration_since(*since) >= TERM_GRACE => {
                    let _ = rustix::process::kill_process(target, Signal::KILL);
                }
                Some(_) => {}
            }
        }
    }

    /// Processes whose Wayland clients show a toplevel on this computer.
    fn pids_with_windows(&self) -> HashSet<i32> {
        self.windows
            .all
            .values()
            .filter(|window| window.wire.is_some() && window.toplevel().is_some())
            .filter_map(|window| {
                let surface = self.surfaces.get(&window.surface)?;
                let client = surface.resource.client()?;
                Some(client.get_credentials(&self.handle).ok()?.pid)
            })
            .collect()
    }
}
