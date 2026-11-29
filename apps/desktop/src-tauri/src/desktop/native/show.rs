//! Windows: showing a window without activating it. Tauri's `show` activates (tao forgets the
//! "don't focus" request once the window exists), which would take the keyboard from the app
//! the person is using.
#![allow(unsafe_code)]

use tauri::WebviewWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindow};

pub(super) fn show_inactive(window: &WebviewWindow) {
    let Ok(handle) = window.hwnd() else {
        return;
    };
    // SAFETY: the handle is this window's, alive while `window` is; ShowWindow only changes its
    // visibility.
    unsafe { ShowWindow(handle.0, SW_SHOWNOACTIVATE) };
}
