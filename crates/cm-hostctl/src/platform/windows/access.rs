//! Whether Windows lets this process see and drive what is on screen right now.
//!
//! Two things get in the way without failing loudly: the secure desktop (UAC prompts, the
//! lock screen), which no ordinary process can read or send input to, and UIPI, which
//! drops input to windows of elevated processes. Checking first turns black screenshots
//! and lost clicks into errors that say why.

#![allow(unsafe_code)]

use windows::Win32::Foundation::{HANDLE, HWND, POINT};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, DESKTOP_CONTROL_FLAGS, DESKTOP_READOBJECTS, GetUserObjectInformationW,
    OpenInputDesktop, UOI_NAME,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetForegroundWindow, GetWindowThreadProcessId, WindowFromPoint,
};

use super::{process, wide};
use crate::platform::{PlatformError, Point};

const SECURE_DESKTOP: &str = "Windows is showing the secure desktop (a UAC prompt or the lock \
     screen), which other programs cannot see or control; someone at this computer has to \
     dismiss it first";

/// Fails while the input desktop is not the user's normal one.
pub(super) fn ensure_input_desktop() -> Result<(), PlatformError> {
    // SAFETY: plain flags; the handle is closed below.
    let desktop = unsafe { OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_READOBJECTS) }
        .map_err(|_| PlatformError::Failed(SECURE_DESKTOP.to_owned()))?;
    let mut name = [0u16; 64];
    // SAFETY: `name` is writable for its full byte length; a desktop handle is a user object.
    let named = unsafe {
        GetUserObjectInformationW(
            HANDLE(desktop.0),
            UOI_NAME,
            Some(name.as_mut_ptr().cast()),
            size_of_val(&name) as u32,
            None,
        )
    };
    // SAFETY: `desktop` came from OpenInputDesktop and is closed once.
    let _ = unsafe { CloseDesktop(desktop) };
    match named {
        Ok(()) if wide::from_wide(&name).eq_ignore_ascii_case("Default") => Ok(()),
        Ok(()) => Err(PlatformError::Failed(SECURE_DESKTOP.to_owned())),
        // Could not tell; let the operation itself report what happens.
        Err(_) => Ok(()),
    }
}

/// Fails when keyboard input would go to an elevated window.
pub(super) fn ensure_can_type() -> Result<(), PlatformError> {
    // SAFETY: no arguments.
    let foreground = unsafe { GetForegroundWindow() };
    ensure_not_elevated(foreground)
}

/// Fails when a click at `point` would land on an elevated window.
pub(super) fn ensure_can_click(point: Point) -> Result<(), PlatformError> {
    ensure_not_elevated(window_at(point))
}

/// The process whose top-level window a click at `point` reaches.
pub(super) fn owner_at(point: Point) -> Option<u32> {
    owner(window_at(point))
}

fn window_at(point: Point) -> HWND {
    let point = POINT {
        x: point.x.floor() as i32,
        y: point.y.floor() as i32,
    };
    // SAFETY: plain value argument.
    let window = unsafe { WindowFromPoint(point) };
    // SAFETY: GetAncestor accepts any handle, returning null for invalid ones.
    let root = unsafe { GetAncestor(window, GA_ROOT) };
    if root.is_invalid() { window } else { root }
}

fn owner(window: HWND) -> Option<u32> {
    if window.is_invalid() {
        return None;
    }
    let mut pid = 0u32;
    // SAFETY: `pid` is a valid out pointer for the call.
    unsafe { GetWindowThreadProcessId(window, Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

fn ensure_not_elevated(window: HWND) -> Result<(), PlatformError> {
    match owner(window) {
        Some(pid) if process::is_more_privileged(pid) => {
            let app = process::app_name(process::executable(pid).as_deref());
            Err(elevated(&app))
        }
        _ => Ok(()),
    }
}

/// The error for input Windows refused or would refuse because of UIPI.
pub(super) fn elevated(app: &str) -> PlatformError {
    PlatformError::Failed(format!(
        "the window of {app} runs as administrator, and Windows does not let Claude Manager \
         (running without administrator rights) control it"
    ))
}
