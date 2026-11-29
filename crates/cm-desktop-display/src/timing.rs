//! Per-frame timings for measuring where a frame's time goes. Off unless
//! `DESKTOP_DISPLAY_TIMING` names a file (a guest-side name, like `DESKTOP_DISPLAY_TRACE`);
//! one line per event: kinds, sizes and times, never content.

use std::fs::File;
use std::io::{LineWriter, Write};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

static LOG: OnceLock<Option<Mutex<LineWriter<File>>>> = OnceLock::new();

fn log() -> Option<&'static Mutex<LineWriter<File>>> {
    LOG.get_or_init(|| {
        let path = std::env::var_os("DESKTOP_DISPLAY_TIMING")?;
        let file = File::create(path).ok()?;
        Some(Mutex::new(LineWriter::new(file)))
    })
    .as_ref()
}

pub(crate) fn is_on() -> bool {
    log().is_some()
}

/// Microseconds since the first call.
pub(crate) fn now_us() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    u64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_micros()).unwrap_or(u64::MAX)
}

pub(crate) fn line(args: std::fmt::Arguments<'_>) {
    if let Some(log) = log()
        && let Ok(mut log) = log.lock()
    {
        let _ = writeln!(log, "{} {args}", now_us());
    }
}

/// What happened to a window since its last frame went out.
#[derive(Debug, Default, Clone, Copy)]
pub(crate) struct FrameTimes {
    /// This computer answered the last frame and the app's callbacks fired.
    pub released_at: Option<u64>,
    /// The first commit with new pixels since the last frame went out.
    pub first_damage_at: Option<u64>,
    pub commits: u32,
}

impl FrameTimes {
    pub fn damaged(&mut self) {
        if !is_on() {
            return;
        }
        self.first_damage_at.get_or_insert_with(now_us);
        self.commits += 1;
    }

    /// The app's drawing time: from its release to its first new pixels, 0 when they were
    /// already waiting.
    pub fn app_us(&self) -> Option<u64> {
        let released = self.released_at?;
        let damaged = self.first_damage_at?;
        Some(damaged.saturating_sub(released))
    }
}
