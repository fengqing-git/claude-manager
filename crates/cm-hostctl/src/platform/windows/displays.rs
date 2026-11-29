//! Monitors and the virtual screen they make up.

#![allow(unsafe_code)]

use windows::Win32::Foundation::{LPARAM, RECT, TRUE};
use windows::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFOEXW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, MONITORINFOF_PRIMARY, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
    SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN,
};
use windows::core::BOOL;

use super::geometry::PixelRect;
use super::{error, wide};
use crate::platform::{Display, PlatformError};

/// Ids for monitors whose device name has no number, kept clear of real display numbers.
const UNNUMBERED_BASE: u32 = 1000;

/// The bounding box of every monitor.
pub(super) fn virtual_screen() -> PixelRect {
    // SAFETY: GetSystemMetrics only reads system state.
    let (left, top, width, height) = unsafe {
        (
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        )
    };
    PixelRect {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// Monitors ordered by id. Ids come from the device names (`\\.\DISPLAY2` is 2), which
/// stay put while monitors come and go, unlike enumeration order.
pub(super) fn displays() -> Result<Vec<Display>, PlatformError> {
    let mut monitors: Vec<HMONITOR> = Vec::new();
    // SAFETY: the callback runs only during this call and `monitors` outlives it.
    let listed = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM((&raw mut monitors) as isize),
        )
    };
    if !listed.as_bool() {
        return Err(error::last_error("listing displays"));
    }
    let mut displays = Vec::with_capacity(monitors.len());
    for (index, monitor) in monitors.into_iter().enumerate() {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        // SAFETY: `info` is a MONITORINFOEXW whose cbSize says so, which GetMonitorInfoW
        // accepts through a MONITORINFO pointer.
        let found = unsafe { GetMonitorInfoW(monitor, (&raw mut info).cast()) };
        if !found.as_bool() {
            // Unplugged between the two calls.
            continue;
        }
        let device = wide::from_wide(&info.szDevice);
        let fallback = UNNUMBERED_BASE + u32::try_from(index).unwrap_or(0);
        displays.push(Display {
            id: display_number(&device).unwrap_or(fallback),
            bounds: PixelRect::from(info.monitorInfo.rcMonitor).to_rect(),
            scale: 1.0,
            is_main: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
        });
    }
    displays.sort_by_key(|display| display.id);
    displays.dedup_by_key(|display| display.id);
    Ok(displays)
}

unsafe extern "system" fn collect_monitor(
    monitor: HMONITOR,
    _: HDC,
    _: *mut RECT,
    list: LPARAM,
) -> BOOL {
    // SAFETY: `list` is the Vec that `displays` passed for the duration of the enumeration.
    let monitors = unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) };
    monitors.push(monitor);
    TRUE
}

/// `\\.\DISPLAY12` → 12.
fn display_number(device: &str) -> Option<u32> {
    let digits = device
        .rfind(|character: char| !character.is_ascii_digit())
        .map_or(device, |last| &device[last + 1..]);
    digits.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_displays_by_their_device_name() {
        assert_eq!(display_number(r"\\.\DISPLAY1"), Some(1));
        assert_eq!(display_number(r"\\.\DISPLAY12"), Some(12));
        assert_eq!(display_number(r"\\.\DISPLAY"), None);
        assert_eq!(display_number(""), None);
    }
}
