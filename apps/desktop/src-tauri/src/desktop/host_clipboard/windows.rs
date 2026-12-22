//! Files copied in Explorer: the clipboard's `CF_HDROP` list.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;

use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, GetClipboardData, GetClipboardSequenceNumber, IsClipboardFormatAvailable,
    OpenClipboard,
};
use windows_sys::Win32::UI::Shell::DragQueryFileW;

const CF_HDROP: u32 = 15;
/// Longer paths than this are not worth pasting.
const MAX_PATH_UNITS: u32 = 32_768;

/// `None` without access to the clipboard, which Windows tells as 0.
pub(super) fn change() -> Option<i64> {
    // SAFETY: Reads the window station's clipboard sequence number; it takes nothing.
    let number = unsafe { GetClipboardSequenceNumber() };
    (number != 0).then_some(i64::from(number))
}

pub(super) fn file_paths(most: usize) -> Vec<PathBuf> {
    // SAFETY: Only queries whether a format is on the clipboard; no handle is kept.
    if unsafe { IsClipboardFormatAvailable(CF_HDROP) } == 0 {
        return Vec::new();
    }
    // SAFETY: A null owner opens the clipboard for reading; `Open` closes it on every path.
    if unsafe { OpenClipboard(std::ptr::null_mut()) } == 0 {
        return Vec::new();
    }
    let _open = Open;
    // SAFETY: The clipboard is open; the handle stays valid until it closes and is only read.
    let drop = unsafe { GetClipboardData(CF_HDROP) };
    if drop.is_null() {
        return Vec::new();
    }
    // SAFETY: `drop` is the clipboard's HDROP; index `u32::MAX` asks for the count.
    let count = unsafe { DragQueryFileW(drop, u32::MAX, std::ptr::null_mut(), 0) };
    (0..count)
        .take(most)
        .filter_map(|index| {
            // SAFETY: A null buffer asks for the length of entry `index`, which exists.
            let len = unsafe { DragQueryFileW(drop, index, std::ptr::null_mut(), 0) };
            if len == 0 || len > MAX_PATH_UNITS {
                return None;
            }
            let mut buffer = vec![0u16; len as usize + 1];
            // SAFETY: `buffer` holds `len` units and the terminating nul.
            let copied = unsafe { DragQueryFileW(drop, index, buffer.as_mut_ptr(), len + 1) };
            buffer.truncate(copied as usize);
            Some(PathBuf::from(OsString::from_wide(&buffer)))
        })
        .collect()
}

struct Open;

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: Closes the clipboard this thread opened above.
        unsafe { CloseClipboard() };
    }
}
