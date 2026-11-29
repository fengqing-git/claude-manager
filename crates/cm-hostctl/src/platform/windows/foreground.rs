//! Bringing a window to the front despite Windows' foreground lock.
//!
//! Windows only lets the process the user is working with change the foreground window;
//! a background process like ours gets a flashing taskbar button instead. The usual ways
//! around it, in order: ask plainly, join the foreground thread's input queue so the
//! request counts as the active app's, then tap Alt, which Windows treats as the user
//! taking charge and unlocks the foreground for the next call.

#![allow(unsafe_code)]

use std::thread;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, KEYBD_EVENT_FLAGS, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput,
    VIRTUAL_KEY, VK_MENU,
};
use windows::Win32::UI::WindowsAndMessaging::{
    BringWindowToTop, GetForegroundWindow, GetWindowThreadProcessId, IsIconic, MSG, PM_NOREMOVE,
    PeekMessageW, SW_RESTORE, SetForegroundWindow, ShowWindow,
};

use crate::platform::PlatformError;

/// How long a granted request may take to show in GetForegroundWindow.
const SETTLE: Duration = Duration::from_millis(250);
const POLL: Duration = Duration::from_millis(10);
/// An unassigned virtual key, pressed inside the Alt tap so releasing Alt does not open
/// the menu bar of whichever app has it.
const NEUTRAL_KEY: VIRTUAL_KEY = VIRTUAL_KEY(0x07);

pub(super) fn bring_to_front(hwnd: HWND) -> Result<(), PlatformError> {
    // SAFETY: plain calls on a window handle; a stale handle only makes them fail.
    unsafe {
        if IsIconic(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        let _ = SetForegroundWindow(hwnd);
    }
    if becomes_foreground(hwnd) {
        return Ok(());
    }
    with_foreground_input(|| {
        // SAFETY: as above.
        unsafe {
            let _ = BringWindowToTop(hwnd);
            let _ = SetForegroundWindow(hwnd);
        }
    });
    if becomes_foreground(hwnd) {
        return Ok(());
    }
    tap_alt();
    // SAFETY: as above.
    unsafe {
        let _ = SetForegroundWindow(hwnd);
    }
    if becomes_foreground(hwnd) {
        return Ok(());
    }
    Err(PlatformError::Failed(
        "Windows did not let the window come to the front; click it instead".to_owned(),
    ))
}

fn becomes_foreground(hwnd: HWND) -> bool {
    let deadline = Instant::now() + SETTLE;
    loop {
        // SAFETY: no arguments.
        if unsafe { GetForegroundWindow() } == hwnd {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(POLL);
    }
}

/// Runs `action` with this thread's input attached to the foreground window's thread.
fn with_foreground_input(action: impl FnOnce()) {
    // SAFETY: plain queries; `msg` is a valid out pointer. Peeking gives this thread the
    // message queue AttachThreadInput requires.
    let (own, foreground) = unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        (
            GetCurrentThreadId(),
            GetWindowThreadProcessId(GetForegroundWindow(), None),
        )
    };
    if foreground == 0 || foreground == own {
        action();
        return;
    }
    // SAFETY: both are live thread ids; the attachment is undone right after.
    let is_attached = unsafe { AttachThreadInput(own, foreground, true) }.as_bool();
    action();
    if is_attached {
        // SAFETY: undoes the attachment made above.
        let _ = unsafe { AttachThreadInput(own, foreground, false) };
    }
}

fn tap_alt() {
    let key = |key: VIRTUAL_KEY, flags: KEYBD_EVENT_FLAGS| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: key,
                dwFlags: flags,
                ..Default::default()
            },
        },
    };
    let none = KEYBD_EVENT_FLAGS(0);
    let inputs = [
        key(VK_MENU, none),
        key(NEUTRAL_KEY, none),
        key(NEUTRAL_KEY, KEYEVENTF_KEYUP),
        key(VK_MENU, KEYEVENTF_KEYUP),
    ];
    // SAFETY: fully initialized INPUT records with their size. A refusal just means the
    // last attempt fails too.
    unsafe { SendInput(&inputs, size_of::<INPUT>() as i32) };
}
