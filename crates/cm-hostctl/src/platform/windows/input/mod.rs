//! Synthetic mouse and keyboard input through SendInput.

#![allow(unsafe_code)]

mod absolute;
mod keyboard;
mod keycodes;
mod path;
mod pointer;

use windows::Win32::Foundation::POINT;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBD_EVENT_FLAGS, KEYBDINPUT,
    KEYEVENTF_EXTENDEDKEY, KEYEVENTF_KEYUP, MAPVK_VK_TO_VSC, MOUSE_EVENT_FLAGS, MOUSEINPUT,
    MapVirtualKeyW, SendInput,
};
use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;

pub(super) use keyboard::{press_keys, type_text};
pub(super) use pointer::pointer;

use self::keycodes::KeyCode;
use super::error;
use crate::platform::{Modifiers, PlatformError, Point};

pub(super) fn cursor() -> Result<Point, PlatformError> {
    let mut point = POINT::default();
    // SAFETY: `point` is a valid out pointer.
    unsafe { GetCursorPos(&mut point) }
        .map_err(|failure| error::failed("reading the pointer position", &failure))?;
    Ok(Point {
        x: point.x.into(),
        y: point.y.into(),
    })
}

/// Hands `inputs` to Windows as one batch, so no other input interleaves.
fn send(inputs: &[INPUT]) -> Result<(), PlatformError> {
    if inputs.is_empty() {
        return Ok(());
    }
    // SAFETY: a slice of fully initialized INPUT records, with their size.
    let sent = unsafe { SendInput(inputs, size_of::<INPUT>() as i32) };
    if sent as usize == inputs.len() {
        return Ok(());
    }
    // UIPI and the secure desktop show up as a short count with "access denied".
    let error = windows::core::Error::from_thread();
    Err(PlatformError::Failed(format!(
        "Windows blocked the input ({error}); the window in front probably runs as \
         administrator, which Claude Manager (running without administrator rights) cannot \
         control"
    )))
}

/// Holds `modifiers` down around `action`, releasing them even when it fails.
fn with_modifiers(
    modifiers: Modifiers,
    action: impl FnOnce() -> Result<(), PlatformError>,
) -> Result<(), PlatformError> {
    let codes = keycodes::modifier_codes(modifiers);
    if codes.is_empty() {
        return action();
    }
    let downs: Vec<INPUT> = codes.iter().map(|&code| key_input(code, false)).collect();
    send(&downs)?;
    let result = action();
    let ups: Vec<INPUT> = codes
        .iter()
        .rev()
        .map(|&code| key_input(code, true))
        .collect();
    let released = send(&ups);
    result.and(released)
}

fn key_input(code: KeyCode, is_up: bool) -> INPUT {
    // SAFETY: a pure table lookup.
    let scan = unsafe { MapVirtualKeyW(u32::from(code.key.0), MAPVK_VK_TO_VSC) };
    let mut flags = KEYBD_EVENT_FLAGS(0);
    if code.is_extended {
        flags |= KEYEVENTF_EXTENDEDKEY;
    }
    if is_up {
        flags |= KEYEVENTF_KEYUP;
    }
    keyboard_input(KEYBDINPUT {
        wVk: code.key,
        wScan: scan as u16,
        dwFlags: flags,
        ..Default::default()
    })
}

fn keyboard_input(input: KEYBDINPUT) -> INPUT {
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 { ki: input },
    }
}

fn mouse_input(dx: i32, dy: i32, data: i32, flags: MOUSE_EVENT_FLAGS) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                // Wheel deltas are signed but travel in a DWORD.
                mouseData: data as u32,
                dwFlags: flags,
                ..Default::default()
            },
        },
    }
}
