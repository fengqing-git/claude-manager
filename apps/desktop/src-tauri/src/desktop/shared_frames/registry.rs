//! What the shell knows about each window's shared-buffer channel.
#![cfg_attr(not(windows), allow(dead_code))]

use std::collections::{HashMap, HashSet};
use std::ffi::OsStr;
use std::sync::Mutex;

use super::decision::Gate;
use super::stash::Stash;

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
    stash: Mutex<Stash>,
    /// Windows whose page could not be given a frame at all: they stay on Tauri's transfer.
    plain: Mutex<HashSet<String>>,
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
            stash: Mutex::new(Stash::default()),
            plain: Mutex::new(HashSet::new()),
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
        let degraded = self.is_plain(label);
        let window = windows
            .get(label)
            .filter(|window| window.channel == channel);
        Gate {
            enabled: self.enabled,
            ready: window.is_some() && !degraded,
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

    /// Keeps a frame for the page to fetch; false when the stash is full.
    pub(super) fn stash(&self, label: &str, channel: u32, index: usize, bytes: Vec<u8>) -> bool {
        self.stash
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .put(label, channel, index, bytes)
    }

    pub(super) fn take_stashed(&self, label: &str, channel: u32, index: usize) -> Option<Vec<u8>> {
        self.stash
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take(label, channel, index)
    }

    /// The window's page could not get a frame; it goes the usual way from now on, also after
    /// it loads again.
    pub(super) fn degrade(&self, label: &str) {
        self.plain
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .insert(label.to_owned());
        self.lock().remove(label);
        self.clear_stash(label);
    }

    /// Like `degrade`, but only for the page that attached with `channel`: a call from a page
    /// that has since loaded again (a stale script) changes nothing. True when it degraded.
    pub(super) fn degrade_current(&self, label: &str, channel: u32) -> bool {
        let is_current = self
            .lock()
            .get(label)
            .is_some_and(|window| window.channel == channel);
        if is_current {
            self.degrade(label);
        }
        is_current
    }

    pub(super) fn is_plain(&self, label: &str) -> bool {
        self.plain
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .contains(label)
    }

    fn clear_stash(&self, label: &str) {
        self.stash
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clear(label);
    }

    /// The window itself is gone: forgets its page, and that it was left on the usual path, so
    /// a later window with the same label starts afresh.
    pub(crate) fn closed(&self, label: &str) -> Option<Tally> {
        self.plain
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(label);
        self.forget(label)
    }

    /// The window's page went away or loads again.
    pub(crate) fn forget(&self, label: &str) -> Option<Tally> {
        self.clear_stash(label);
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
    use cm_desktop_wire::MAX_SOUND_BYTES;
    use pretty_assertions::assert_eq;
    use tauri::ipc::InvokeResponseBody;

    use super::super::decision::{Reason, Verdict, judge};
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

    /// Sound comes on a channel of its own, which no page offers for shared buffers.
    #[test]
    fn sound_stays_on_tauris_own_transfer() {
        let frames = SharedFrames::new(true, false);
        frames.ready("desktop-1", 5);
        let sound = InvokeResponseBody::Raw(vec![0; MAX_SOUND_BYTES]);
        assert_eq!(
            judge("desktop-1", &sound, frames.gate("desktop-1", 6)),
            Verdict::Leave(Reason::NotReady)
        );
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
    fn forgetting_a_window_drops_what_it_never_fetched() {
        let frames = SharedFrames::new(true, false);
        assert!(frames.stash("desktop-1", 5, 0, vec![1]));
        assert!(frames.stash("desktop-2", 5, 0, vec![2]));
        frames.forget("desktop-1");
        assert_eq!(frames.take_stashed("desktop-1", 5, 0), None);
        assert_eq!(frames.take_stashed("desktop-2", 5, 0), Some(vec![2]));
        assert_eq!(frames.take_stashed("desktop-2", 5, 0), None);
    }

    #[test]
    fn a_degraded_window_stays_plain_after_it_loads_again() {
        let frames = SharedFrames::new(true, false);
        frames.ready("desktop-1", 5);
        assert!(frames.stash("desktop-1", 5, 0, vec![1]));
        frames.degrade("desktop-1");
        assert!(!frames.gate("desktop-1", 5).ready);
        assert_eq!(frames.take_stashed("desktop-1", 5, 0), None);
        assert!(frames.forget("desktop-1").is_none());
        assert!(frames.is_plain("desktop-1"));
        frames.ready("desktop-1", 9);
        assert!(!frames.gate("desktop-1", 9).ready);
        assert!(!frames.is_plain("desktop-2"));
    }

    #[test]
    fn a_stale_page_cannot_degrade_the_window() {
        let frames = SharedFrames::new(true, false);
        frames.ready("desktop-1", 9);
        assert!(!frames.degrade_current("desktop-1", 5));
        assert!(!frames.degrade_current("desktop-2", 9));
        assert!(frames.gate("desktop-1", 9).ready);
        assert!(!frames.is_plain("desktop-1"));
        assert!(frames.degrade_current("desktop-1", 9));
        assert!(frames.is_plain("desktop-1"));
    }

    #[test]
    fn a_closed_window_leaves_no_mark_for_the_next_one_with_its_label() {
        let frames = SharedFrames::new(true, false);
        frames.ready("desktop-1", 5);
        frames.degrade("desktop-1");
        frames.closed("desktop-1");
        assert!(!frames.is_plain("desktop-1"));
        frames.ready("desktop-1", 7);
        assert!(frames.gate("desktop-1", 7).ready);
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
