//! Clipboard text (CF_UNICODETEXT).

#![allow(unsafe_code)]

use std::thread;
use std::time::Duration;

use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::Memory::{
    GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalSize, GlobalUnlock,
};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
};
use windows::core::w;

use super::{error, wide};
use crate::platform::PlatformError;

/// Other apps hold the clipboard open for moments at a time; wait for them this long.
const OPEN_ATTEMPTS: u32 = 20;
const OPEN_PAUSE: Duration = Duration::from_millis(15);

pub(super) fn text() -> Result<Option<String>, PlatformError> {
    let _open = OpenClipboardGuard::open(None)?;
    let format = u32::from(CF_UNICODETEXT.0);
    // SAFETY: the clipboard is open.
    if unsafe { IsClipboardFormatAvailable(format) }.is_err() {
        return Ok(None);
    }
    // SAFETY: the clipboard is open; the handle stays owned by the clipboard.
    let handle = unsafe { GetClipboardData(format) }
        .map_err(|error| error::failed("reading the clipboard", &error))?;
    let memory = HGLOBAL(handle.0);
    // SAFETY: CF_UNICODETEXT data is a global memory block; locking pins it until unlocked.
    let pointer = unsafe { GlobalLock(memory) }.cast::<u16>();
    if pointer.is_null() {
        return Err(error::last_error("reading the clipboard"));
    }
    // SAFETY: the locked block is GlobalSize bytes long; we read whole UTF-16 units of it.
    let units = unsafe { std::slice::from_raw_parts(pointer, GlobalSize(memory) / 2) };
    let text = wide::from_wide(units);
    // SAFETY: balances the GlobalLock above. Its "error" on reaching zero locks is expected.
    let _ = unsafe { GlobalUnlock(memory) };
    Ok(Some(text))
}

pub(super) fn set_text(text: &str) -> Result<(), PlatformError> {
    if text.contains('\0') {
        return Err(PlatformError::Failed(
            "clipboard text cannot contain NUL characters".to_owned(),
        ));
    }
    let units = wide::to_wide(text);
    // EmptyClipboard makes the opener the owner, and SetClipboardData fails without one.
    let owner = OwnerWindow::create()?;
    let _open = OpenClipboardGuard::open(Some(owner.0))?;
    // SAFETY: the clipboard is open.
    unsafe { EmptyClipboard() }.map_err(|error| error::failed("clearing the clipboard", &error))?;
    // SAFETY: allocates a movable block for the clipboard; freed below unless handed over.
    let memory = unsafe { GlobalAlloc(GMEM_MOVEABLE, units.len() * 2) }
        .map_err(|error| error::failed("writing the clipboard", &error))?;
    // SAFETY: locking the block we just allocated.
    let pointer = unsafe { GlobalLock(memory) }.cast::<u16>();
    if pointer.is_null() {
        // SAFETY: the block is ours and not handed over.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(error::last_error("writing the clipboard"));
    }
    // SAFETY: the block holds exactly `units.len()` u16s and does not overlap `units`.
    unsafe {
        std::ptr::copy_nonoverlapping(units.as_ptr(), pointer, units.len());
        let _ = GlobalUnlock(memory);
    }
    // SAFETY: the clipboard is open and owned; on success it takes over the block.
    if let Err(failure) =
        unsafe { SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0))) }
    {
        // SAFETY: the clipboard refused the block, so it is still ours.
        let _ = unsafe { GlobalFree(Some(memory)) };
        return Err(error::failed("writing the clipboard", &failure));
    }
    Ok(())
}

/// The open clipboard, closed on drop.
struct OpenClipboardGuard;

impl OpenClipboardGuard {
    fn open(owner: Option<HWND>) -> Result<Self, PlatformError> {
        let mut last = None;
        for attempt in 0..OPEN_ATTEMPTS {
            if attempt > 0 {
                thread::sleep(OPEN_PAUSE);
            }
            // SAFETY: `owner` is null or our live message window.
            match unsafe { OpenClipboard(owner) } {
                Ok(()) => return Ok(Self),
                Err(error) => last = Some(error),
            }
        }
        let detail = last.map(|error| error.to_string()).unwrap_or_default();
        Err(PlatformError::Failed(format!(
            "another app is holding the clipboard open ({detail})"
        )))
    }
}

impl Drop for OpenClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: balances the successful OpenClipboard.
        let _ = unsafe { CloseClipboard() };
    }
}

/// A message-only window to own the clipboard while we write it. It is destroyed right
/// after, so nobody waits on it for clipboard messages that a thread without a message loop
/// would never answer.
struct OwnerWindow(HWND);

impl OwnerWindow {
    fn create() -> Result<Self, PlatformError> {
        // SAFETY: the predefined STATIC class needs no registration; the window is
        // message-only and destroyed on drop.
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("STATIC"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
        }
        .map_err(|error| error::failed("preparing the clipboard", &error))?;
        Ok(Self(hwnd))
    }
}

impl Drop for OwnerWindow {
    fn drop(&mut self) {
        // SAFETY: our own window, destroyed once on the thread that created it.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}
