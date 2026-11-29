//! Waiting for system callbacks while the desktop loop owns the main thread.
//!
//! The desktop runs a plain loop on the main thread, with no NSApplication or run loop
//! turning. Some frameworks deliver completion handlers or state updates (NSWorkspace's list
//! of applications) through the main run loop, so whoever waits on the main thread services
//! it in short slices instead of blocking outright.

#![allow(unsafe_code)]

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

use objc2::MainThreadMarker;
use objc2_core_foundation::{CFRunLoop, CFRunLoopRunResult, kCFRunLoopDefaultMode};

/// How long one wait sleeps before servicing the main run loop again.
const SLICE: Duration = Duration::from_millis(2);
/// Upper bound on sources handled in one drain, so a chatty source cannot keep us here.
const MAX_SOURCES_PER_DRAIN: usize = 32;

/// Handles whatever the main run loop has pending, without waiting. Does nothing off the
/// main thread.
pub(super) fn drain() {
    if MainThreadMarker::new().is_none() {
        return;
    }
    // SAFETY: kCFRunLoopDefaultMode is an immutable constant CoreFoundation initialises before
    // any code runs.
    let mode = unsafe { kCFRunLoopDefaultMode };
    for _ in 0..MAX_SOURCES_PER_DRAIN {
        if CFRunLoop::run_in_mode(mode, 0.0, true) != CFRunLoopRunResult::HandledSource {
            break;
        }
    }
}

/// Waits up to `timeout` for the first reply, servicing the main run loop meanwhile when
/// called on the main thread. `None` on timeout or when every sender is gone.
pub(super) fn wait_for<T>(replies: &Receiver<T>, timeout: Duration) -> Option<T> {
    let deadline = Instant::now() + timeout;
    let is_main_thread = MainThreadMarker::new().is_some();
    loop {
        if is_main_thread {
            drain();
        }
        let now = Instant::now();
        if now >= deadline {
            return replies.try_recv().ok();
        }
        let wait = if is_main_thread {
            SLICE.min(deadline - now)
        } else {
            deadline - now
        };
        match replies.recv_timeout(wait) {
            Ok(reply) => return Some(reply),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}
