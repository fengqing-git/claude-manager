//! Windows: showing a window on top without activating it. tao makes a window that may not take
//! the focus `WS_EX_NOACTIVATE`, but Tauri's `show` still activates it. Coordinates are physical
//! pixels of the virtual screen (the app is per-monitor aware).
#![allow(unsafe_code)]

use tauri::{Runtime, WebviewWindow};
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONULL, MONITORINFO, MonitorFromWindow,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetClientRect, GetCursorPos, GetWindowRect, HWND_NOTOPMOST, HWND_TOPMOST, SW_HIDE,
    SW_SHOWNOACTIVATE, SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOOWNERZORDER, SWP_NOSIZE,
    SetWindowPos, ShowWindow,
};

use super::Layer;
use super::geometry::{Border, Point, Rect};

/// Where the pointer is. Any thread.
pub(super) fn pointer() -> Option<Point> {
    let mut point = POINT { x: 0, y: 0 };
    // SAFETY: a valid out pointer.
    if unsafe { GetCursorPos(&mut point) } == 0 {
        return None;
    }
    Some(Point {
        x: f64::from(point.x),
        y: f64::from(point.y),
    })
}

/// On the main thread: the window's page at `frame`, topmost, shown without activating it.
/// Moving it onto a monitor of another scale makes tao resize it for that scale, so the frame is
/// set again once it is there, and once more after showing in case the move waited for that.
pub(super) fn show_at(window: &WebviewWindow, frame: Rect, layer: Layer) {
    let Ok(handle) = window.hwnd() else {
        return;
    };
    let hwnd = handle.0;
    put(hwnd, frame);
    put(hwnd, frame);
    // SAFETY: this window's handle, alive while `window` is; showing it does not activate it.
    unsafe {
        ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
    put(hwnd, frame);
    // Asked for as it was made, when there was no button to take away yet.
    if layer == Layer::Window
        && let Err(error) = window.set_skip_taskbar(true)
    {
        tracing::debug!(%error, "could not keep a window off the taskbar");
    }
}

/// Natively, as it was shown: tao has not heard that it shows, and would leave it there.
pub(super) fn hide(window: &WebviewWindow) {
    if let Ok(handle) = window.hwnd() {
        // SAFETY: this window's handle, alive while `window` is.
        unsafe {
            ShowWindow(handle.0, SW_HIDE);
        }
    }
}

pub(super) fn frame(window: &WebviewWindow) -> Option<Rect> {
    let (_, page) = window_and_page(window.hwnd().ok()?.0)?;
    Some(page)
}

pub(super) fn move_to(window: &WebviewWindow, frame: Rect) {
    if let Ok(handle) = window.hwnd() {
        put(handle.0, frame);
    }
}

/// The bounds of the monitor most of `window` is on, going by where it was before it was
/// minimized or hidden. None for a window that is on none. Any thread.
pub(crate) fn monitor_of(window: HWND) -> Option<Rect> {
    // SAFETY: a window handle; a gone window gives a null monitor.
    let monitor = unsafe { MonitorFromWindow(window, MONITOR_DEFAULTTONULL) };
    if monitor.is_null() {
        return None;
    }
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        rcMonitor: RECT::default(),
        rcWork: RECT::default(),
        dwFlags: 0,
    };
    // SAFETY: a monitor handle and a MONITORINFO with its size set.
    if unsafe { GetMonitorInfoW(monitor, &mut info) } == 0 {
        return None;
    }
    let bounds = info.rcMonitor;
    Some(Rect {
        x: f64::from(bounds.left),
        y: f64::from(bounds.top),
        width: f64::from(bounds.right - bounds.left),
        height: f64::from(bounds.bottom - bounds.top),
    })
}

/// Topmost, with its page at `frame`.
fn put(hwnd: HWND, frame: Rect) {
    let border = window_and_page(hwnd).map_or_else(Border::default, |(window, page)| {
        Border::between(window, page)
    });
    let window = border.around(frame);
    // SAFETY: a window of this thread's; nothing here activates it.
    unsafe {
        SetWindowPos(
            hwnd,
            HWND_TOPMOST,
            window.x as i32,
            window.y as i32,
            window.width as i32,
            window.height as i32,
            SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_FRAMECHANGED,
        );
    }
}

/// Where the whole window is, and its page in it.
fn window_and_page(hwnd: HWND) -> Option<(Rect, Rect)> {
    let (mut window, mut page, mut origin) =
        (RECT::default(), RECT::default(), POINT { x: 0, y: 0 });
    // SAFETY: a window of this thread's, and valid out pointers.
    let is_known = unsafe {
        GetWindowRect(hwnd, &mut window) != 0
            && GetClientRect(hwnd, &mut page) != 0
            && ClientToScreen(hwnd, &mut origin) != 0
    };
    let rect = |x: i32, y: i32, width: i32, height: i32| Rect {
        x: f64::from(x),
        y: f64::from(y),
        width: f64::from(width),
        height: f64::from(height),
    };
    is_known.then(|| {
        let (width, height) = (window.right - window.left, window.bottom - window.top);
        (
            rect(window.left, window.top, width, height),
            rect(origin.x, origin.y, page.right, page.bottom),
        )
    })
}

/// Puts an ordinary window above every other one for once, without activating it: where Windows
/// keeps the app from coming to the front, its window is seen all the same.
pub(crate) fn raise<R: Runtime>(window: &WebviewWindow<R>) {
    let Ok(handle) = window.hwnd() else {
        return;
    };
    for layer in [HWND_TOPMOST, HWND_NOTOPMOST] {
        // SAFETY: this window's handle, alive while `window` is; only its order changes.
        unsafe {
            SetWindowPos(
                handle.0,
                layer,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            );
        }
    }
}
