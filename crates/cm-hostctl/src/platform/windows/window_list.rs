//! Top-level application windows, front to back.

#![allow(unsafe_code)]

use std::collections::HashMap;

use windows::Win32::Foundation::{HWND, LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumWindows, FindWindowExW, GWL_EXSTYLE, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW,
    GetWindowRect, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindow, IsWindowVisible, WS_EX_APPWINDOW, WS_EX_TOOLWINDOW,
};
use windows::core::{BOOL, w};

use super::geometry::PixelRect;
use super::{error, process, wide};
use crate::platform::{PlatformError, WindowInfo};

/// Titles longer than this are cut; nobody needs a 10,000-character caption.
const TITLE_LIMIT: i32 = 1024;

/// A window worth showing Claude, with the facts every caller needs.
pub(super) struct AppWindow {
    pub(super) hwnd: HWND,
    pub(super) pid: u32,
    pub(super) title: String,
    pub(super) bounds: PixelRect,
    pub(super) is_minimized: bool,
    pub(super) is_on_screen: bool,
}

/// Visible, titled, uncloaked top-level windows that are not tool windows, in z-order.
pub(super) fn app_windows() -> Result<Vec<AppWindow>, PlatformError> {
    let mut handles: Vec<HWND> = Vec::new();
    // SAFETY: the callback runs only during this call and `handles` outlives it.
    unsafe { EnumWindows(Some(collect_window), LPARAM((&raw mut handles) as isize)) }
        .map_err(|error| error::failed("listing windows", &error))?;
    Ok(handles.into_iter().filter_map(app_window).collect())
}

/// [`app_windows`] in the shape the tools report.
pub(super) fn window_infos() -> Result<Vec<WindowInfo>, PlatformError> {
    // SAFETY: no arguments.
    let foreground = unsafe { GetForegroundWindow() };
    let mut names: HashMap<u32, String> = HashMap::new();
    let infos = app_windows()?
        .into_iter()
        .map(|window| {
            let app = names
                .entry(window.pid)
                .or_insert_with(|| process::app_name(process::executable(window.pid).as_deref()))
                .clone();
            WindowInfo {
                id: window_id(window.hwnd),
                pid: window.pid,
                app,
                title: window.title,
                bounds: window.bounds.to_rect(),
                is_focused: window.hwnd == foreground,
                is_minimized: window.is_minimized,
                is_on_screen: window.is_on_screen,
            }
        })
        .collect();
    Ok(infos)
}

pub(super) fn window_id(hwnd: HWND) -> u64 {
    hwnd.0.addr() as u64
}

/// The live window behind an id from [`window_id`].
pub(super) fn window_handle(id: u64) -> Result<HWND, PlatformError> {
    let not_found = || PlatformError::NotFound(format!("window {id}"));
    let address = usize::try_from(id).map_err(|_| not_found())?;
    let hwnd = HWND(std::ptr::without_provenance_mut(address));
    // SAFETY: IsWindow accepts any value and only reports whether it names a window.
    if id == 0 || !unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        return Err(not_found());
    }
    Ok(hwnd)
}

/// The window as people see it: DWM's frame without the invisible resize borders.
pub(super) fn frame_bounds(hwnd: HWND) -> Result<PixelRect, PlatformError> {
    let mut rect = RECT::default();
    // SAFETY: `rect` is the RECT this attribute writes, with its size passed along.
    let framed = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut rect).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if framed.is_err() {
        // SAFETY: `rect` is a valid out pointer.
        unsafe { GetWindowRect(hwnd, &mut rect) }
            .map_err(|error| error::failed("reading the window's position", &error))?;
    }
    Ok(PixelRect::from(rect))
}

/// The process that draws the window. Store apps' frames belong to ApplicationFrameHost;
/// the app itself owns the CoreWindow inside.
pub(super) fn owning_pid(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out pointer.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    if class_name(hwnd) == "ApplicationFrameWindow" {
        // SAFETY: searches the children of a live window; no pointers kept.
        if let Ok(core) =
            unsafe { FindWindowExW(Some(hwnd), None, w!("Windows.UI.Core.CoreWindow"), None) }
        {
            let mut core_pid = 0u32;
            // SAFETY: `core_pid` is a valid out pointer.
            unsafe { GetWindowThreadProcessId(core, Some(&mut core_pid)) };
            if core_pid != 0 {
                return core_pid;
            }
        }
    }
    pid
}

unsafe extern "system" fn collect_window(hwnd: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the Vec that `app_windows` passed for the duration of EnumWindows.
    let handles = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
    handles.push(hwnd);
    TRUE
}

fn app_window(hwnd: HWND) -> Option<AppWindow> {
    // SAFETY: these read-only queries accept any window handle.
    let (is_visible, extended_style, is_minimized) = unsafe {
        (
            IsWindowVisible(hwnd).as_bool(),
            GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32,
            IsIconic(hwnd).as_bool(),
        )
    };
    let is_tool =
        extended_style & WS_EX_TOOLWINDOW.0 != 0 && extended_style & WS_EX_APPWINDOW.0 == 0;
    if !is_visible || is_tool || is_cloaked(hwnd) {
        return None;
    }
    let title = title(hwnd);
    // Progman is the desktop itself.
    if title.is_empty() || class_name(hwnd) == "Progman" {
        return None;
    }
    let bounds = frame_bounds(hwnd).ok()?;
    // SAFETY: plain value arguments.
    let monitor = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONULL) };
    Some(AppWindow {
        hwnd,
        pid: owning_pid(hwnd),
        title,
        bounds,
        is_minimized,
        is_on_screen: !is_minimized && !monitor.is_invalid(),
    })
}

/// Cloaked windows exist but are not drawn: suspended Store apps, other virtual desktops.
fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: `cloaked` is the DWORD this attribute writes.
    let read = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        )
    };
    read.is_ok() && cloaked != 0
}

/// The caption. For other processes' windows Windows answers from its own copy without
/// messaging the window, so a hung app cannot block this.
pub(super) fn title(hwnd: HWND) -> String {
    // SAFETY: read-only query on any handle.
    let length = unsafe { GetWindowTextLengthW(hwnd) }.clamp(0, TITLE_LIMIT);
    if length == 0 {
        return String::new();
    }
    let mut buffer = vec![0u16; length as usize + 1];
    // SAFETY: the slice tells the call how much it may write.
    let copied = unsafe { GetWindowTextW(hwnd, &mut buffer) }.max(0) as usize;
    wide::from_wide(&buffer[..copied.min(buffer.len())])
}

fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: the slice tells the call how much it may write.
    let copied = unsafe { GetClassNameW(hwnd, &mut buffer) }.max(0) as usize;
    wide::from_wide(&buffer[..copied.min(buffer.len())])
}
