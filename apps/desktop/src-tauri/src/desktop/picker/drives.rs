//! Windows' local drives for the picker: fixed and removable ones, never network drives,
//! whose first look can hang for long when the server is away.
#![allow(unsafe_code)]

use std::path::PathBuf;

use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

pub(super) fn local_drives() -> Vec<PathBuf> {
    // SAFETY: no arguments; returns a bit mask of the drives that exist.
    let mask = unsafe { GetLogicalDrives() };
    (0..26u8)
        .filter(|bit| mask & (1 << bit) != 0)
        .filter_map(|bit| {
            let root = format!("{}:\\", char::from(b'A' + bit));
            let wide: Vec<u16> = root.encode_utf16().chain(Some(0)).collect();
            // SAFETY: `wide` is a NUL-terminated UTF-16 string that outlives the call.
            let kind = unsafe { GetDriveTypeW(wide.as_ptr()) };
            matches!(kind, DRIVE_REMOVABLE | DRIVE_FIXED).then(|| PathBuf::from(root))
        })
        .collect()
}
