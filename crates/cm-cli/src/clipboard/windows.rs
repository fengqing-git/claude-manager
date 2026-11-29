//! Through the Win32 clipboard, as Unicode text.
#![allow(unsafe_code)]

use std::io;
use std::time::Duration;

use windows_sys::Win32::Foundation::{GlobalFree, HGLOBAL};
use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows_sys::Win32::System::Ole::CF_UNICODETEXT;

/// Another program may hold the clipboard for a moment.
const OPEN_ATTEMPTS: u32 = 10;
const OPEN_RETRY: Duration = Duration::from_millis(20);

pub(super) fn is_available() -> bool {
    true
}

pub(super) fn write(text: &str) -> io::Result<()> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let memory = Global::with(&wide)?;
    let _open = OpenClipboardGuard::open()?;
    // SAFETY: This thread has the clipboard open.
    if unsafe { EmptyClipboard() } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: The clipboard is open, and `memory` is a movable global block holding a
    // NUL-terminated UTF-16 string, as CF_UNICODETEXT requires.
    if unsafe { SetClipboardData(u32::from(CF_UNICODETEXT), memory.0) }.is_null() {
        return Err(io::Error::last_os_error());
    }
    // The system owns the block now.
    std::mem::forget(memory);
    Ok(())
}

struct OpenClipboardGuard;

impl OpenClipboardGuard {
    fn open() -> io::Result<Self> {
        let mut attempt = 1;
        loop {
            // SAFETY: Without an owner window the clipboard is opened for this task.
            if unsafe { OpenClipboard(std::ptr::null_mut()) } != 0 {
                return Ok(Self);
            }
            if attempt == OPEN_ATTEMPTS {
                return Err(io::Error::last_os_error());
            }
            attempt += 1;
            std::thread::sleep(OPEN_RETRY);
        }
    }
}

impl Drop for OpenClipboardGuard {
    fn drop(&mut self) {
        // SAFETY: Only constructed after OpenClipboard succeeded on this thread.
        unsafe { CloseClipboard() };
    }
}

/// A movable global memory block, freed unless handed to the clipboard.
struct Global(HGLOBAL);

impl Global {
    fn with(units: &[u16]) -> io::Result<Self> {
        // SAFETY: Allocating has no preconditions; a null handle is checked below.
        let handle = unsafe { GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(units)) };
        if handle.is_null() {
            return Err(io::Error::last_os_error());
        }
        let global = Self(handle);
        // SAFETY: `handle` is a live movable block owned by `global`.
        let target = unsafe { GlobalLock(handle) }.cast::<u16>();
        if target.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: The block holds exactly `units.len()` u16 values and cannot overlap `units`.
        unsafe { std::ptr::copy_nonoverlapping(units.as_ptr(), target, units.len()) };
        // SAFETY: Balances the GlobalLock above.
        unsafe { GlobalUnlock(handle) };
        Ok(global)
    }
}

impl Drop for Global {
    fn drop(&mut self) {
        // SAFETY: The block is still ours: it was not handed to the clipboard.
        unsafe { GlobalFree(self.0) };
    }
}
