//! Applications: the processes behind the windows, and activating or quitting them.

#![allow(unsafe_code)]

use std::collections::HashSet;

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::{PROCESS_TERMINATE, TerminateProcess};
use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, PostMessageW, WM_CLOSE};

use super::window_list::{self, AppWindow};
use super::{error, foreground, process};
use crate::platform::{AppInfo, AppTarget, PlatformError};

/// Exit code for force-quit processes, so logs can tell them from crashes.
const FORCED_EXIT_CODE: u32 = 1;

/// Processes owning at least one app window, front-most first.
pub(super) fn apps() -> Result<Vec<AppInfo>, PlatformError> {
    let foreground = foreground_pid();
    let mut seen = HashSet::new();
    let apps = window_list::app_windows()?
        .into_iter()
        .filter(|window| seen.insert(window.pid))
        .map(|window| {
            let path = process::executable(window.pid);
            AppInfo {
                pid: window.pid,
                name: process::app_name(path.as_deref()),
                id: process::user_model_id(window.pid),
                path,
                is_active: Some(window.pid) == foreground,
            }
        })
        .collect();
    Ok(apps)
}

pub(super) fn activate(target: &AppTarget) -> Result<(), PlatformError> {
    let windows = target_windows(target)?;
    // Prefer a window the user can see over a minimized one.
    let window = windows
        .iter()
        .find(|window| !window.is_minimized)
        .or_else(|| windows.first())
        .ok_or_else(|| no_windows(target))?;
    foreground::bring_to_front(window.hwnd)
}

pub(super) fn quit(target: &AppTarget, force: bool) -> Result<(), PlatformError> {
    if force {
        return terminate(pid(target));
    }
    let windows = target_windows(target)?;
    if windows.is_empty() {
        return Err(no_windows(target));
    }
    for window in windows {
        // Posted, not sent: a hung app must not hang us. The app may still ask to save.
        // SAFETY: plain message to a window that existed a moment ago; a vanished window
        // just makes the call fail.
        unsafe { PostMessageW(Some(window.hwnd), WM_CLOSE, WPARAM(0), LPARAM(0)) }
            .map_err(|error| error::failed("asking the app to close", &error))?;
    }
    Ok(())
}

/// The app's windows, front-most first.
fn target_windows(target: &AppTarget) -> Result<Vec<AppWindow>, PlatformError> {
    let pid = pid(target);
    Ok(window_list::app_windows()?
        .into_iter()
        .filter(|window| window.pid == pid)
        .collect())
}

fn pid(target: &AppTarget) -> u32 {
    let AppTarget::Pid(pid) = target;
    *pid
}

fn terminate(pid: u32) -> Result<(), PlatformError> {
    let handle = process::open(pid, PROCESS_TERMINATE)
        .map_err(|error| PlatformError::Failed(format!("cannot end process {pid}: {error}")))?;
    // SAFETY: a live process handle opened with PROCESS_TERMINATE.
    unsafe { TerminateProcess(handle.raw(), FORCED_EXIT_CODE) }
        .map_err(|error| error::failed(&format!("ending process {pid}"), &error))
}

fn foreground_pid() -> Option<u32> {
    // SAFETY: no arguments.
    let window = unsafe { GetForegroundWindow() };
    (!window.is_invalid()).then(|| window_list::owning_pid(window))
}

fn no_windows(target: &AppTarget) -> PlatformError {
    PlatformError::NotFound(format!("a window of process {}", pid(target)))
}
