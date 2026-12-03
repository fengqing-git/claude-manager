//! The AppKit calls the helper and Claude Manager need: which bundle runs, the Dock icon,
//! who is in front, and passing the active app on (macOS 14's cooperative activation).
#![allow(unsafe_code)]

use objc2::{AnyThread, MainThreadMarker};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationOptions, NSImage, NSRunningApplication, NSWorkspace,
};
use objc2_foundation::{NSBundle, NSData, NSString};

/// This program's bundle identifier; none outside a bundle.
pub(super) fn bundle_identifier() -> Option<String> {
    NSBundle::mainBundle()
        .bundleIdentifier()
        .map(|id| id.to_string())
}

/// Shows `png` as this app's Dock icon, in ⌘Tab and the Dock alike.
pub(super) fn set_dock_icon(png: &[u8]) -> bool {
    let Some(main_thread) = MainThreadMarker::new() else {
        return false;
    };
    let data = NSData::with_bytes(png);
    let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
        return false;
    };
    // SAFETY: on the main thread (checked above); the image is a valid, retained NSImage.
    unsafe { NSApplication::sharedApplication(main_thread).setApplicationIconImage(Some(&image)) };
    true
}

/// Whether this app is the active one.
pub(super) fn is_active() -> bool {
    NSRunningApplication::currentApplication().isActive()
}

/// The process of the app in front, whose menu bar shows.
pub(super) fn frontmost_process() -> Option<i32> {
    NSWorkspace::sharedWorkspace()
        .frontmostApplication()
        .map(|app| app.processIdentifier())
}

/// Makes the app of `process` active, from this one: macOS lets it when this app is the
/// active one (the person just clicked in it).
pub(super) fn activate_process(process: i32) -> bool {
    let Some(app) = NSRunningApplication::runningApplicationWithProcessIdentifier(process) else {
        return false;
    };
    app.activateFromApplication_options(
        &NSRunningApplication::currentApplication(),
        NSApplicationActivationOptions::empty(),
    )
}

/// Lets the app with `bundle_identifier` become active when it asks, if this one is.
pub(super) fn yield_activation(bundle_identifier: &str) {
    if let Some(main_thread) = MainThreadMarker::new()
        && is_active()
    {
        NSApplication::sharedApplication(main_thread)
            .yieldActivationToApplicationWithBundleIdentifier(&NSString::from_str(
                bundle_identifier,
            ));
    }
}

/// Asks to become the active app; macOS grants it only when the active app let it.
pub(super) fn activate_self() {
    if let Some(main_thread) = MainThreadMarker::new() {
        NSApplication::sharedApplication(main_thread).activate();
    }
}
