//! Whether one of the app's windows has the keyboard. On Windows the window's own flag turns
//! false as soon as WebView2's child window takes the focus, which every click into the page
//! does, so there the system says which window is in front.

use tauri::{Runtime, Window};

#[cfg(not(windows))]
pub(crate) fn has_focus<R: Runtime>(window: &Window<R>) -> bool {
    window.is_focused().unwrap_or(false)
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub(crate) fn has_focus<R: Runtime>(window: &Window<R>) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow;
    let Ok(handle) = window.hwnd() else {
        return false;
    };
    // SAFETY: takes nothing; returns the window in front, or null while none is.
    let front = unsafe { GetForegroundWindow() };
    !front.is_null() && front == handle.0
}
