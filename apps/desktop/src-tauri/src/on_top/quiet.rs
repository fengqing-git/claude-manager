//! macOS: making a window without the app coming to the front. The webview library asks the
//! system to activate the app each time it makes a webview (wry, `-[NSApplication activate]`).
//! Once the app has a window on screen, macOS 27 does so while the app in front is the one that
//! started this program, as Claude Manager starts a linked window's: the person's next keys go
//! to the new window. While another app is in front it refuses. So the app's own application
//! object answers that request itself: it passes it on, but for as long as somebody here asked
//! for quiet.
#![allow(unsafe_code)]

use std::ffi::CStr;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Once, mpsc};

use objc2::ffi::class_addMethod;
use objc2::runtime::{AnyClass, AnyObject, Imp, Sel};
use objc2::{ClassType, MainThreadMarker, sel};
use objc2_app_kit::NSApplication;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{AppHandle, Runtime};

/// How many windows are being made quietly now.
static MAKING: AtomicUsize = AtomicUsize::new(0);
/// The whole app was opened out of the way, and its main window has not shown yet.
static IS_OUT_OF_THE_WAY: AtomicBool = AtomicBool::new(false);

/// Runs `make`, which makes a window; the app does not come to the front for it.
pub(crate) fn quietly<T>(main_thread: MainThreadMarker, make: impl FnOnce() -> T) -> T {
    install(main_thread);
    kept_back(make)
}

/// [`quietly`] from any thread: `make` runs on the main thread, and what it made comes back.
pub(crate) fn quietly_on_the_main_thread<R: Runtime, T: Send + 'static>(
    app: &AppHandle<R>,
    make: impl FnOnce(&AppHandle<R>) -> T + Send + 'static,
) -> tauri::Result<T> {
    let (answer, answered) = mpsc::sync_channel(1);
    let handle = app.clone();
    app.run_on_main_thread(move || {
        if let Some(main_thread) = MainThreadMarker::new() {
            let _ = answer.send(quietly(main_thread, || make(&handle)));
        }
    })?;
    let made = answered.recv();
    made.map_err(|_| tauri_runtime::Error::FailedToReceiveMessage.into())
}

/// Runs `make` while the app's requests to come to the front go nowhere.
fn kept_back<T>(make: impl FnOnce() -> T) -> T {
    struct Making;
    impl Drop for Making {
        fn drop(&mut self) {
            MAKING.fetch_sub(1, Ordering::SeqCst);
        }
    }
    MAKING.fetch_add(1, Ordering::SeqCst);
    let _making = Making;
    make()
}

/// Keeps the app from coming to the front by itself until [`let_go`]: for one opened out of
/// the way, from before its first window.
pub(crate) fn out_of_the_way<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("out-of-the-way")
        .setup(|_, _| {
            if let Some(main_thread) = MainThreadMarker::new() {
                install(main_thread);
            }
            IS_OUT_OF_THE_WAY.store(true, Ordering::SeqCst);
            Ok(())
        })
        .build()
}

/// The person has the app's main window now: it is an ordinary app.
pub(crate) fn let_go() {
    IS_OUT_OF_THE_WAY.store(false, Ordering::SeqCst);
}

fn is_quiet() -> bool {
    MAKING.load(Ordering::SeqCst) > 0 || IS_OUT_OF_THE_WAY.load(Ordering::SeqCst)
}

/// Gives the application object's own class (tao's) an `activate` of its own, over
/// `NSApplication`'s. Once.
fn install(main_thread: MainThreadMarker) {
    static INSTALLED: Once = Once::new();
    INSTALLED.call_once(|| {
        let app = NSApplication::sharedApplication(main_thread);
        let class: &AnyClass = (*app).class();
        if class == NSApplication::class() {
            tracing::warn!("the application object has no class of its own; not touching AppKit's");
            return;
        }
        const TYPES: &CStr = c"v@:";
        let implementation: extern "C-unwind" fn(&AnyObject, Sel) = activate;
        // SAFETY: a registered class, and a method that takes and returns what `activate` does:
        // the object and the selector, nothing back.
        let is_added = unsafe {
            class_addMethod(
                std::ptr::from_ref(class).cast_mut(),
                sel!(activate),
                std::mem::transmute::<extern "C-unwind" fn(&AnyObject, Sel), Imp>(implementation),
                TYPES.as_ptr(),
            )
        };
        if !is_added.as_bool() {
            tracing::warn!("the application object answers `activate` itself already");
        }
    });
}

extern "C-unwind" fn activate(app: &AnyObject, selector: Sel) {
    if is_quiet() {
        tracing::debug!("the app stays where it is");
        return;
    }
    let Some(method) = NSApplication::class().instance_method(selector) else {
        return;
    };
    // SAFETY: NSApplication's own `activate`, which has this signature.
    let original = unsafe {
        std::mem::transmute::<Imp, extern "C-unwind" fn(&AnyObject, Sel)>(method.implementation())
    };
    original(app, selector);
}

#[cfg(test)]
mod tests {
    use std::panic::{self, AssertUnwindSafe};

    use super::*;

    /// One test alone counts here, since the count is the whole program's.
    #[test]
    fn keeps_the_app_back_for_as_long_as_a_window_is_being_made() {
        assert!(!is_quiet());
        let made = kept_back(|| {
            assert!(is_quiet());
            kept_back(|| assert!(is_quiet()));
            assert!(is_quiet(), "the first one is still being made");
            7
        });
        assert_eq!(made, 7);
        assert!(!is_quiet());
        let broken = panic::catch_unwind(AssertUnwindSafe(|| kept_back(|| panic!("no window"))));
        assert!(broken.is_err());
        assert!(!is_quiet(), "one that could not be made holds nothing back");
    }
}
