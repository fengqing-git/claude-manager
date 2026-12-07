//! The hidden resize after a live light/dark switch or a new scale (see `crate::repaint`): when
//! it starts, what the app's commits mean meanwhile, and the timer that keeps it bounded.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use calloop::timer::{TimeoutAction, Timer};
use cm_desktop_wire::MAX_BUFFER_SIDE;
use wayland_server::Resource;

use crate::geometry::Rect;
use crate::linux::state::{State, trace};
use crate::linux::window::WindowKey;
use crate::repaint::{Cause, Due, MAX_ATTEMPTS, Refresh, Seen, Watch, temporary_size};
use crate::scale::Scale;

/// A toplevel kept from its hidden resize (a popup open) is looked at again this often.
const BUSY_RETRY: Duration = Duration::from_millis(250);

/// `DESKTOP_DISPLAY_RESCALE_RESIZE=0` leaves toplevels still drawing at an old scale as they
/// are, for measuring.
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

    /// The scale changed: each shown toplevel that hears its scale gets its hidden resize if it
    /// still draws at another one a moment later (see `Watch::rescale`).
    pub fn scale_changed(&mut self) {
        let now = Instant::now();
        let toplevels: Vec<WindowKey> = self
            .windows
            .all
            .iter()
            .filter(|(_, window)| window.wire.is_some() && window.toplevel().is_some())
            .filter(|(_, window)| {
                self.surfaces
                    .get(&window.surface)
                    .is_some_and(|surface| surface.fractional.is_some())
            })
            .map(|(key, _)| *key)
            .collect();
        for key in toplevels {
            // A light/dark switch's resize comes anyway and brings the new scale with it; should
            // it be given up, a new scale's wait takes over (`repaint_tick`).
            let is_switching = self
                .repaints
                .watches
                .get(&key)
                .is_some_and(|watch| watch.cause == Cause::Appearance);
            if !is_switching {
                self.repaints.watches.insert(key, Watch::rescale(now));
            }
        }
        if let Some(next) = self.repaints.next_due(now) {
            self.arm_repaints(next);
        }
    }

    /// The scale a toplevel that hears its scale still draws at, when it is not the screen's.
    fn stale_scale(&self, key: WindowKey) -> Option<Scale> {
        let window = self.windows.get(key)?;
        let surface = self.surfaces.get(&window.surface)?;
        (surface.fractional.is_some()
            && surface.has_content
            && surface.drawn_scale != self.output.scale)
            .then_some(surface.drawn_scale)
    }

    /// Whether a toplevel told a new scale a moment ago needs its hidden resize. Quiet about it
    /// on a retry (`is_retry`: busy before), but for a toplevel that draws at the scale by now.
    fn is_rescale_due(&self, key: WindowKey, is_retry: bool) -> bool {
        let scale = self.output.scale;
        let Some(stale) = self.stale_scale(key) else {
            trace(&format!("scale: a toplevel draws at {scale}"));
            return false;
        };
        let is_on = is_rescale_resize_on();
        if is_retry {
            return is_on;
        }
        let then = if is_on {
            "a hidden resize follows"
        } else {
            "left as it is"
        };
        trace(&format!(
            "scale: a toplevel still draws at {stale}, not {scale}; {then}"
        ));
        is_on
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
            Some(refresh) => {
                let cause = refresh.cause;
                let label = cause.label();
                match refresh.commit(acked, drawn) {
                    Seen::Hidden { restore } => {
                        if restore {
                            trace(&format!(
                                "{label}: drew {}×{} out of sight",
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
                            "{label}: hidden resize done in {took} ms, {hidden} commits hidden, {}×{} again",
                            drawn.0, drawn.1
                        ));
                        // A newer switch's wait, if any, brings its own resize.
                        if again && attempt + 1 < MAX_ATTEMPTS {
                            self.repaints
                                .watches
                                .entry(key)
                                .or_insert_with(|| Watch::again(now, attempt + 1, cause));
                            self.arm_repaints(now);
                        }
                        false
                    }
                }
            }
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

    fn start_refresh(&mut self, key: WindowKey, attempt: u8, cause: Cause, now: Instant) -> Start {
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
        let refresh = Refresh::new(drawn, shorter, serial, attempt, cause, now);
        if let Due::Wait(at) = refresh.due(now) {
            self.arm_repaints(at);
        }
        self.repaints.refreshes.insert(key, refresh);
        trace(&format!(
            "{}: a hidden resize to {}×{} (attempt {})",
            cause.label(),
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
            "{}: gave up hiding a resize after {} commits",
            refresh.cause.label(),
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
        let refreshes: Vec<(WindowKey, Due, Cause)> = self
            .repaints
            .refreshes
            .iter()
            .map(|(key, refresh)| (*key, refresh.due(now), refresh.cause))
            .collect();
        for (key, due, cause) in refreshes {
            match due {
                Due::Wait(_) => {}
                Due::Restore => {
                    trace(&format!(
                        "{}: no shorter frame in time; the real size again",
                        cause.label()
                    ));
                    self.restore_size(key, now);
                }
                Due::GiveUp => self.give_up_refresh(key),
            }
        }
        let due: Vec<(WindowKey, u8, Cause, bool)> = self
            .repaints
            .watches
            .iter()
            .filter(|(_, watch)| watch.due() <= now)
            .map(|(key, watch)| (*key, watch.attempt, watch.cause, watch.is_postponed()))
            .collect();
        for (key, attempt, cause, is_retry) in due {
            if cause == Cause::Scale && !self.is_rescale_due(key, is_retry) {
                self.repaints.watches.remove(&key);
                continue;
            }
            match self.start_refresh(key, attempt, cause, now) {
                Start::Started | Start::Skipped => {
                    self.repaints.watches.remove(&key);
                }
                Start::Busy => {
                    let is_waiting = self
                        .repaints
                        .watches
                        .get_mut(&key)
                        .is_some_and(|watch| watch.postpone(now + BUSY_RETRY));
                    if is_waiting {
                        continue;
                    }
                    // A light/dark switch's wait is over; a toplevel still at an old scale (a
                    // new one came meanwhile) waits for its resize as long as it takes.
                    if self.stale_scale(key).is_some() {
                        self.repaints.watches.insert(key, Watch::rescale(now));
                    } else {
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
