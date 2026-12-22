//! Windows: where the focus is, in physical pixels of the virtual screen (the app is
//! per-monitor aware).
#![allow(unsafe_code)]

use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetClassNameW, GetForegroundWindow, IsIconic};

use crate::on_top::geometry::Point;
use crate::on_top::windows::monitor_of;

/// The desktop's own windows: clicking the wallpaper makes them the foreground, and they span
/// every monitor, so they say nothing of which one has the focus.
const DESKTOP_CLASSES: [&str; 2] = ["Progman", "WorkerW"];

/// The centre of the monitor with the foreground window. `None` when the desktop or nothing has
/// the focus, so the pointer decides. Any thread; never waits on another app.
pub(super) fn focus_point() -> Option<Point> {
    // SAFETY: takes nothing; the handle may be null.
    let front = unsafe { GetForegroundWindow() };
    // SAFETY: IsIconic takes any window handle.
    if front.is_null() || unsafe { IsIconic(front) } != 0 || is_desktop(front) {
        return None;
    }
    monitor_of(front).map(|monitor| monitor.centre())
}

fn is_desktop(window: HWND) -> bool {
    let mut name = [0u16; 32];
    // SAFETY: a buffer and its length in characters.
    let length = unsafe { GetClassNameW(window, name.as_mut_ptr(), name.len() as i32) };
    let Ok(length) = usize::try_from(length) else {
        return false;
    };
    let class = String::from_utf16_lossy(&name[..length.min(name.len())]);
    DESKTOP_CLASSES.contains(&class.as_str())
}
