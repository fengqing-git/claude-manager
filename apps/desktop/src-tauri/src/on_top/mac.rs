//! macOS: ordering a window in front without activating the app. tao's `show` calls
//! `makeKeyAndOrderFront:`, which orders an inactive app's window behind the active app's, and
//! its `set_position` converts physical pixels by the scale of the screen the window is on now,
//! not the one it goes to; the frame is set here in points instead.
#![allow(unsafe_code)]

use objc2_app_kit::{
    NSFloatingWindowLevel, NSStatusWindowLevel, NSWindow, NSWindowCollectionBehavior,
};
use objc2_core_graphics::CGEvent;
use objc2_foundation::{NSPoint, NSRect, NSSize};
use tauri::WebviewWindow;

use super::Layer;
use super::geometry::{Point, Rect};

/// Where the pointer is. Any thread.
pub(super) fn pointer() -> Option<Point> {
    let event = CGEvent::new(None)?;
    let location = CGEvent::location(Some(&event));
    Some(Point {
        x: location.x,
        y: location.y,
    })
}

/// On the main thread: the window at `frame`, ordered in front of every app's windows without
/// activating this one.
pub(super) fn show_at(window: &WebviewWindow, frame: Rect, layer: Layer) {
    let Some(ns_window) = ns_window(window) else {
        return;
    };
    if let Some(frame) = cocoa(window, frame) {
        ns_window.setFrame_display(frame, false);
    }
    // Over full-screen apps and on every Space.
    let everywhere = NSWindowCollectionBehavior::CanJoinAllSpaces
        | NSWindowCollectionBehavior::FullScreenAuxiliary;
    let (level, behavior) = match layer {
        // Outside ⌘` cycling.
        Layer::Display => (
            NSStatusWindowLevel,
            everywhere
                | NSWindowCollectionBehavior::Stationary
                | NSWindowCollectionBehavior::IgnoresCycle,
        ),
        Layer::Window => (NSFloatingWindowLevel, everywhere),
    };
    ns_window.setLevel(level);
    ns_window.setCollectionBehavior(behavior);
    ns_window.setHidesOnDeactivate(false);
    ns_window.orderFrontRegardless();
}

pub(super) fn hide(window: &WebviewWindow) {
    if let Some(ns_window) = ns_window(window) {
        ns_window.orderOut(None);
    }
}

pub(super) fn frame(window: &WebviewWindow) -> Option<Rect> {
    quartz(window, ns_window(window)?.frame())
}

pub(super) fn move_to(window: &WebviewWindow, frame: Rect) {
    if let (Some(ns_window), Some(frame)) = (ns_window(window), cocoa(window, frame)) {
        ns_window.setFrame_display(frame, true);
    }
}

/// On the main thread.
pub(crate) fn ns_window(window: &WebviewWindow) -> Option<&NSWindow> {
    let pointer = window.ns_window().ok()?;
    // SAFETY: tao's NSWindow for this window, alive while `window` is; on the main thread.
    unsafe { pointer.cast::<NSWindow>().as_ref() }
}

/// `frame` as Cocoa counts: up from the bottom of the main display, the one at Quartz's origin.
/// Nobody can tell while every display sleeps; a window keeps the frame it has then.
pub(crate) fn cocoa(window: &WebviewWindow, frame: Rect) -> Option<NSRect> {
    let main_height = main_display_height(window)?;
    Some(NSRect::new(
        NSPoint::new(frame.x, main_height - frame.y - frame.height),
        NSSize::new(frame.width, frame.height),
    ))
}

/// The other way round.
pub(crate) fn quartz(window: &WebviewWindow, frame: NSRect) -> Option<Rect> {
    let main_height = main_display_height(window)?;
    Some(Rect {
        x: frame.origin.x,
        y: main_height - frame.origin.y - frame.size.height,
        width: frame.size.width,
        height: frame.size.height,
    })
}

/// The height in points of the display at Quartz's origin.
fn main_display_height(window: &WebviewWindow) -> Option<f64> {
    let monitors = window.available_monitors().ok()?;
    monitors
        .iter()
        .find(|monitor| monitor.position().x == 0 && monitor.position().y == 0)
        .map(|monitor| f64::from(monitor.size().height) / monitor.scale_factor())
}
