//! The guard process: a menu bar item and the global stop shortcut while accounts control
//! this computer.

#![allow(unsafe_code)]

mod hotkey;
mod status_item;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};

use objc2::MainThreadMarker;
use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSEventMask};
use objc2_foundation::{NSDate, NSDefaultRunLoopMode};

use super::super::{GuardView, PlatformError};
use hotkey::HotKey;
use status_item::StatusItem;

/// How often the loop looks for a new view when no event wakes it.
const POLL_SECONDS: f64 = 0.25;

pub(crate) fn run_guard(
    views: mpsc::Receiver<GuardView>,
    stop: Box<dyn Fn() + Send>,
) -> Result<(), PlatformError> {
    let mtm = MainThreadMarker::new().ok_or_else(|| {
        PlatformError::Failed("the guard has to run on the main thread".to_owned())
    })?;
    // AppKit would abort us: no menu bar item can show until the daemon restarts.
    if super::session::is_lost() {
        return Err(PlatformError::GuiSessionLost);
    }
    let app = NSApplication::sharedApplication(mtm);
    // A menu bar item only: no Dock icon, no menu bar of our own, never the active app.
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    app.finishLaunching();

    let requested = Arc::new(AtomicBool::new(false));
    // The menu still works without the shortcut, so a clash only costs the shortcut.
    let hot_key = HotKey::register(Arc::clone(&requested))
        .inspect_err(|error| tracing::warn!(%error, "stop shortcut unavailable"))
        .ok();
    let item = StatusItem::show(mtm, Arc::clone(&requested));

    loop {
        let mut latest = None;
        let is_disconnected = loop {
            match views.try_recv() {
                Ok(view) => latest = Some(view),
                Err(mpsc::TryRecvError::Empty) => break false,
                Err(mpsc::TryRecvError::Disconnected) => break true,
            }
        };
        if let Some(view) = latest {
            item.update(&view);
        }
        if is_disconnected {
            break;
        }
        autoreleasepool(|_| {
            let until = NSDate::dateWithTimeIntervalSinceNow(POLL_SECONDS);
            // SAFETY: NSDefaultRunLoopMode is an immutable constant Foundation initialises at
            // load.
            let mode = unsafe { NSDefaultRunLoopMode };
            if let Some(event) = app.nextEventMatchingMask_untilDate_inMode_dequeue(
                NSEventMask::Any,
                Some(&until),
                mode,
                true,
            ) {
                app.sendEvent(&event);
            }
        });
        if requested.swap(false, Ordering::SeqCst) {
            tracing::info!("stop requested from the menu bar or the shortcut");
            stop();
        }
    }
    item.remove();
    drop(hot_key);
    Ok(())
}
