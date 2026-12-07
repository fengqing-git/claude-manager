//! What the shell knows about each window's shared-buffer channel.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::HashMap;
use std::ffi::OsStr;
use std::sync::Mutex;

use super::decision::Gate;

// The switch, `CM_DESKTOP_SHARED_FRAMES=0` (also `off`, `false`, `no`), leaves every frame on
// Tauri's own transfer, so one build can be measured both ways. It is read through
// `EnvOverride::DesktopSharedFrames`, which the installed app follows too.

/// Test and debug builds only: with this set, every post to the page fails, to show the
/// inline fallback keeps the picture going.
#[cfg(any(debug_assertions, feature = "shared-frames-fault"))]
pub(super) const FAULT: &str = "CM_DESKTOP_SHARED_FRAMES_FAULT";

/// Shared memory failing this many times in a row leaves the page on Tauri's transfer.
const TRIP_AFTER: u32 = 3;

pub(super) fn parse_switch(value: Option<&OsStr>) -> bool {
    let Some(value) = value.and_then(OsStr::to_str) else {
        return true;
    };
    !matches!(
        value.trim().to_ascii_lowercase().as_str(),
        "0" | "off" | "false" | "no"
    )
}

/// Windows the shell hands frames to in shared memory, and how that goes.
pub(crate) struct SharedFrames {
    enabled: bool,
    fault: bool,
    windows: Mutex<HashMap<String, Window>>,
}

struct Window {
    channel: u32,
    in_a_row: u32,
    tripped: bool,
    shared: u64,
    fallbacks: u64,
}

/// What a failed post did to its window's tally.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Failure {
    pub(super) fallbacks: u64,
    pub(super) tripped: bool,
}

/// What a window's tally was when its page went away.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Tally {
    pub(crate) shared: u64,
    pub(crate) fallbacks: u64,
}

impl SharedFrames {
    pub(crate) fn from_env() -> Self {
        let enabled = parse_switch(
            cm_client::env_override(cm_client::EnvOverride::DesktopSharedFrames).as_deref(),
        );
        #[cfg(any(debug_assertions, feature = "shared-frames-fault"))]
        let fault = std::env::var_os(FAULT).is_some_and(|value| !value.is_empty());
        #[cfg(not(any(debug_assertions, feature = "shared-frames-fault")))]
        let fault = false;
        Self::new(enabled, fault)
    }

    pub(super) fn new(enabled: bool, fault: bool) -> Self {
        Self {
            enabled,
            fault,
            windows: Mutex::new(HashMap::new()),
        }
    }

    pub(super) fn enabled(&self) -> bool {
        self.enabled
    }

    pub(super) fn fault(&self) -> bool {
        self.fault
    }

    /// The window's page asked for shared buffers on `channel` and the runtime can give them.
    pub(super) fn ready(&self, label: &str, channel: u32) {
        let window = Window {
            channel,
            in_a_row: 0,
            tripped: false,
            shared: 0,
            fallbacks: 0,
        };
        self.lock().insert(label.to_owned(), window);
    }

    pub(super) fn gate(&self, label: &str, channel: u32) -> Gate {
        let windows = self.lock();
        let window = windows
            .get(label)
            .filter(|window| window.channel == channel);
        Gate {
            enabled: self.enabled,
            ready: window.is_some(),
            tripped: window.is_some_and(|window| window.tripped),
        }
    }

    /// A frame reached the page; true for the window's first.
    pub(super) fn shared(&self, label: &str, channel: u32) -> bool {
        let mut windows = self.lock();
        let Some(window) = windows
            .get_mut(label)
            .filter(|window| window.channel == channel)
        else {
            return false;
        };
        window.in_a_row = 0;
        window.shared += 1;
        window.shared == 1
    }

    /// A frame could not be posted and went to the page inline instead.
    pub(super) fn failed(&self, label: &str, channel: u32) -> Failure {
        let mut windows = self.lock();
        let Some(window) = windows
            .get_mut(label)
            .filter(|window| window.channel == channel)
        else {
            return Failure {
                fallbacks: 0,
                tripped: false,
            };
        };
        window.fallbacks += 1;
        window.in_a_row += 1;
        let trips = !self.fault && !window.tripped && window.in_a_row >= TRIP_AFTER;
        window.tripped |= trips;
        Failure {
            fallbacks: window.fallbacks,
            tripped: trips,
        }
    }

    /// The window's page went away or loads again.
    pub(crate) fn forget(&self, label: &str) -> Option<Tally> {
        let window = self.lock().remove(label)?;
        Some(Tally {
            shared: window.shared,
            fallbacks: window.fallbacks,
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Window>> {
        self.windows
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;

    use super::*;

    #[test]
    fn the_switch_is_on_unless_asked_off() {
        assert!(parse_switch(None));
        assert!(parse_switch(Some(OsStr::new("1"))));
        assert!(parse_switch(Some(OsStr::new(""))));
        for off in ["0", "off", "OFF", " false ", "no"] {
            assert!(!parse_switch(Some(OsStr::new(off))), "{off}");
        }
    }

    #[test]
    fn only_the_attached_channel_is_ready() {
        let frames = SharedFrames::new(true, false);
        assert!(!frames.gate("desktop-1", 5).ready);
        frames.ready("desktop-1", 5);
        assert!(frames.gate("desktop-1", 5).ready);
        assert!(!frames.gate("desktop-1", 6).ready);
        assert!(!frames.gate("desktop-2", 5).ready);
        assert!(frames.forget("desktop-1").is_some());
        assert!(!frames.gate("desktop-1", 5).ready);
    }

    #[test]
    fn a_window_that_attaches_again_starts_over() {
        let frames = SharedFrames::new(true, false);
        frames.ready("desktop-1", 5);
        for _ in 0..3 {
            frames.failed("desktop-1", 5);
        }
        assert!(frames.gate("desktop-1", 5).tripped);
        frames.ready("desktop-1", 9);
        assert!(!frames.gate("desktop-1", 9).tripped);
        assert!(!frames.gate("desktop-1", 5).ready);
    }

    #[test]
    fn repeated_failures_trip_but_a_success_resets_the_run() {
        let frames = SharedFrames::new(true, false);
        frames.ready("desktop-1", 5);
        assert_eq!(
            frames.failed("desktop-1", 5),
            Failure {
                fallbacks: 1,
                tripped: false
            }
        );
        assert!(frames.shared("desktop-1", 5));
        frames.failed("desktop-1", 5);
        frames.failed("desktop-1", 5);
        assert!(!frames.gate("desktop-1", 5).tripped);
        assert_eq!(
            frames.failed("desktop-1", 5),
            Failure {
                fallbacks: 4,
                tripped: true
            }
        );
        assert!(frames.gate("desktop-1", 5).tripped);
        assert_eq!(
            frames.forget("desktop-1"),
            Some(Tally {
                shared: 1,
                fallbacks: 4
            })
        );
    }

    #[test]
    fn a_forced_failure_never_trips() {
        let frames = SharedFrames::new(true, true);
        frames.ready("desktop-1", 5);
        for _ in 0..20 {
            assert!(!frames.failed("desktop-1", 5).tripped);
        }
        assert!(!frames.gate("desktop-1", 5).tripped);
    }

    #[test]
    fn only_the_first_frame_is_news() {
        let frames = SharedFrames::new(true, false);
        frames.ready("desktop-1", 5);
        assert!(frames.shared("desktop-1", 5));
        assert!(!frames.shared("desktop-1", 5));
        assert!(!frames.shared("desktop-2", 5));
    }
}
