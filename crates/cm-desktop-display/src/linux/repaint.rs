//! The hidden resize after a live light/dark switch (see `crate::repaint`): when it starts,
//! what the app's commits mean meanwhile, and the timer that keeps it bounded.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use cm_desktop_wire::MAX_BUFFER_SIDE;
use wayland_server::Resource;

use crate::geometry::Rect;
use crate::linux::state::{State, trace};
use crate::linux::window::WindowKey;
use crate::repaint::{Due, MAX_ATTEMPTS, Refresh, Seen, Watch, temporary_size};

/// A toplevel kept from its hidden resize (a popup open) is looked at again this often.
const BUSY_RETRY: Duration = Duration::from_millis(250);

/// `DESKTOP_DISPLAY_RESCALE_RESIZE=0` leaves toplevels redrawn at a new scale as they are, for
/// measuring.
fn is_rescale_resize_on() -> bool {
    static IS_ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *IS_ON.get_or_init(|| {
        std::env::var_os("DESKTOP_DISPLAY_RESCALE_RESIZE").is_none_or(|value| value != "0")
    })
}

#[derive(Default)]
pub(crate) struct Repaints {
    watches: HashMap<WindowKey, Watch>,
    refreshes: HashMap<WindowKey, Refresh>,
    armed_at: Option<Instant>,
}

impl Repaints {
    /// Whether the window's last commit is one this computer must not see.
    pub fn is_hidden(&self, key: WindowKey) -> bool {
        self.refreshes.get(&key).is_some_and(Refresh::is_hidden)
    }

    pub fn forget(&mut self, key: WindowKey) {
        self.watches.remove(&key);
        self.refreshes.remove(&key);
    }

    fn next_due(&self, now: Instant) -> Option<Instant> {
        let watches = self.watches.values().map(Watch::due);
        let refreshes = self
            .refreshes
            .values()
            .map(|refresh| match refresh.due(now) {
                Due::Wait(at) => at,
                Due::Restore | Due::GiveUp => now,
            });
        watches.chain(refreshes).min()
    }
}

enum Start {
    Started,
    Busy,
    Skipped,
}

impl State {
    /// This computer switched light or dark: each toplevel shown gets its hidden resize once
    /// the app has repainted it. A newer switch starts the wait again.
    pub fn appearance_switched(&mut self) {
        let now = Instant::now();
        let toplevels: Vec<WindowKey> = self
            .windows
            .all
            .iter()
            .filter(|(_, window)| window.wire.is_some() && window.toplevel().is_some())
            .map(|(key, _)| *key)
            .collect();
        for key in toplevels {
            self.repaints.watches.insert(key, Watch::new(now));
        }
        if let Some(next) = self.repaints.next_due(now) {
            self.arm_repaints(next);
        }
    }

    /// A shown toplevel redrew at a new scale in a buffer of the same size (a maximized window
    /// when the scale changes): Chromium's software renderer before 160 can keep drawing at the
    /// old scale then, until its buffer changes size. The hidden resize of a light/dark switch
    /// changes it, out of sight.
    pub fn rescaled_in_place(&mut self, key: WindowKey) {
        if !is_rescale_resize_on() {
            trace("scale: a toplevel redrew at a new scale in place; left as it is");
            return;
        }
        trace("scale: a toplevel redrew at a new scale in place; a hidden resize follows");
        let now = Instant::now();
        self.repaints
            .watches
            .entry(key)
            .or_insert_with(|| Watch::again(now, 0));
        self.arm_repaints(now);
    }

    /// A shown toplevel's commit, its geometry applied, before it goes to this computer.
    pub fn repaint_commit(&mut self, key: WindowKey, damage: &[Rect], is_resized: bool) {
        let now = Instant::now();
        let Some(window) = self.windows.get(key) else {
            return;
        };
        let acked = window.acked_serial;
        let drawn = self
            .geometry(key)
            .map_or((0, 0), |geometry| (geometry.width, geometry.height));
        let is_hidden = match self.repaints.refreshes.get_mut(&key) {
            None => false,
            Some(refresh) => match refresh.commit(acked, drawn) {
                Seen::Hidden { restore } => {
                    if restore {
                        trace(&format!(
                            "appearance: drew {}×{} out of sight",
                            drawn.0, drawn.1
                        ));
                        self.restore_size(key, now);
                    }
                    true
                }
                Seen::Unchanged => false,
                Seen::Done { again } => {
                    let (hidden, attempt) = (refresh.hidden_commits, refresh.attempt);
                    let took = now.saturating_duration_since(refresh.since).as_millis();
                    self.repaints.refreshes.remove(&key);
                    trace(&format!(
                        "appearance: hidden resize done in {took} ms, {hidden} commits hidden, {}×{} again",
                        drawn.0, drawn.1
                    ));
                    // A newer switch's wait, if any, brings its own resize.
                    if again && attempt + 1 < MAX_ATTEMPTS {
                        self.repaints
                            .watches
                            .entry(key)
                            .or_insert_with(|| Watch::again(now, attempt + 1));
                        self.arm_repaints(now);
                    }
                    false
                }
            },
        };
        if !is_hidden && !is_resized {
            self.note_repaint(key, damage, now);
        }
    }

    /// This computer configured the toplevel: its size is the real one from now on.
    pub fn repaint_configured(&mut self, key: WindowKey, serial: u32) {
        if let Some(refresh) = self.repaints.refreshes.get_mut(&key) {
            refresh.host_configured(serial, Instant::now());
        }
    }

    fn note_repaint(&mut self, key: WindowKey, damage: &[Rect], now: Instant) {
        let Some(watch) = self.repaints.watches.get_mut(&key) else {
            return;
        };
        let area = self
            .windows
            .get(key)
            .and_then(|window| self.surfaces.get(&window.surface))
            .map_or(0, |surface| surface.canvas.bounds().area());
        let changed = damage.iter().map(Rect::area).sum();
        if watch.commit(changed, area, now) {
            let after = now.saturating_duration_since(watch.since()).as_millis();
            let due = watch.due();
            trace(&format!(
                "appearance: a toplevel repainted {after} ms after the switch"
            ));
            self.arm_repaints(due);
        }
    }

    fn start_refresh(&mut self, key: WindowKey, attempt: u8, now: Instant) -> Start {
        let Some(window) = self.windows.get(key) else {
            return Start::Skipped;
        };
        let Some(toplevel) = window.toplevel() else {
            return Start::Skipped;
        };
        if window.wire.is_none() || !window.is_configure_sent {
            return Start::Skipped;
        }
        if self.repaints.refreshes.contains_key(&key) || !self.windows.children(key).is_empty() {
            return Start::Busy;
        }
        // A size of 0 lets the app choose: there would be nothing to go back to.
        if toplevel.size.0 <= 0 || toplevel.size.1 <= 0 {
            return Start::Skipped;
        }
        let Some(drawn) = self
            .geometry(key)
            .map(|geometry| (geometry.width, geometry.height))
        else {
            return Start::Skipped;
        };
        let scale = self.output.whole_scale().max(1);
        let max_height = match toplevel.limits.max.1 {
            0 => MAX_BUFFER_SIDE as i32 / scale,
            max => max.min(MAX_BUFFER_SIDE as i32 / scale),
        };
        let states = toplevel.states;
        let can_grow = !states.maximized && !states.fullscreen;
        let Some(shorter) = temporary_size(drawn, toplevel.limits.min.1, max_height, can_grow)
        else {
            return Start::Skipped;
        };
        let serial = self.next_serial();
        let Some(window) = self.windows.get_mut(key) else {
            return Start::Skipped;
        };
        let Some(toplevel) = window.toplevel() else {
            return Start::Skipped;
        };
        let bytes = states.to_bytes(toplevel.resource.version());
        toplevel.resource.configure(shorter.0, shorter.1, bytes);
        window.xdg_surface.configure(serial);
        window.last_configure = serial;
        let refresh = Refresh::new(drawn, shorter, serial, attempt, now);
        if let Due::Wait(at) = refresh.due(now) {
            self.arm_repaints(at);
        }
        self.repaints.refreshes.insert(key, refresh);
        trace(&format!(
            "appearance: a hidden resize to {}×{} (attempt {})",
            shorter.0,
            shorter.1,
            attempt + 1
        ));
        Start::Started
    }

    /// Configures the size and state this computer asked for again.
    fn restore_size(&mut self, key: WindowKey, now: Instant) {
        let serial = self.next_serial();
        let Some(window) = self.windows.get_mut(key) else {
            self.repaints.forget(key);
            return;
        };
        if let Some(toplevel) = window.toplevel() {
            let bytes = toplevel.states.to_bytes(toplevel.resource.version());
            toplevel
                .resource
                .configure(toplevel.size.0, toplevel.size.1, bytes);
            window.xdg_surface.configure(serial);
            window.last_configure = serial;
        }
        let Some(refresh) = self.repaints.refreshes.get_mut(&key) else {
            return;
        };
        refresh.restored(serial, now);
        if let Due::Wait(at) = refresh.due(now) {
            self.arm_repaints(at);
        }
    }

    /// The app never came back in time: this computer gets whatever it shows now, whole.
    fn give_up_refresh(&mut self, key: WindowKey) {
        let Some(refresh) = self.repaints.refreshes.remove(&key) else {
            return;
        };
        trace(&format!(
            "appearance: gave up hiding a resize after {} commits",
            refresh.hidden_commits
        ));
        if refresh.is_hidden() {
            self.announce_geometry(key);
            self.damage_whole_window(key);
            self.try_send_frame(key);
        }
    }

    fn repaint_tick(&mut self) {
        let now = Instant::now();
        let refreshes: Vec<(WindowKey, Due)> = self
            .repaints
            .refreshes
            .iter()
            .map(|(key, refresh)| (*key, refresh.due(now)))
            .collect();
        for (key, due) in refreshes {
            match due {
                Due::Wait(_) => {}
                Due::Restore => {
                    trace("appearance: no shorter frame in time; the real size again");
                    self.restore_size(key, now);
                }
                Due::GiveUp => self.give_up_refresh(key),
            }
        }
        let due: Vec<(WindowKey, u8)> = self
            .repaints
            .watches
            .iter()
            .filter(|(_, watch)| watch.due() <= now)
            .map(|(key, watch)| (*key, watch.attempt))
            .collect();
        for (key, attempt) in due {
            match self.start_refresh(key, attempt, now) {
                Start::Started | Start::Skipped => {
                    self.repaints.watches.remove(&key);
                }
                Start::Busy => {
                    let is_waiting = self
                        .repaints
                        .watches
                        .get_mut(&key)
                        .is_some_and(|watch| watch.postpone(now + BUSY_RETRY));
                    if !is_waiting {
                        self.repaints.watches.remove(&key);
                    }
                }
            }
        }
        if let Some(next) = self.repaints.next_due(now) {
            self.arm_repaints(next);
        }
    }

    /// Makes sure the timer fires by `at`.
    fn arm_repaints(&mut self, at: Instant) {
        if self.repaints.armed_at.is_some_and(|armed| armed <= at) {
            return;
        }
        let armed = self.loop_handle.insert_source(
            Timer::from_deadline(at),
            move |_, _, state: &mut State| {
                if state.repaints.armed_at == Some(at) {
                    state.repaints.armed_at = None;
                }
                state.repaint_tick();
                TimeoutAction::Drop
            },
        );
        if armed.is_ok() {
            self.repaints.armed_at = Some(at);
        }
    }
}
