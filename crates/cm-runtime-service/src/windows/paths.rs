#![allow(unsafe_code)]

use std::io;
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::SHGetKnownFolderPath;

pub(super) fn known(id: &windows_sys::core::GUID, token: HANDLE) -> io::Result<PathBuf> {
    let mut pointer = null_mut();
    // SAFETY: known folder identity and token come from trusted Windows APIs.
    let status = unsafe { SHGetKnownFolderPath(id, 0, token, &mut pointer) };
    if status < 0 {
        return Err(io::Error::from_raw_os_error(status));
    }
    let mut length = 0;
    // SAFETY: the successful API returns a terminated allocation.
    while length < 32768 && unsafe { *pointer.add(length) } != 0 {
        length += 1;
    }
    let result = if length == 32768 {
        Err(io::Error::other("known folder path exceeds limit"))
    } else {
        // SAFETY: preceding bounded scan established the UTF-16 string extent.
        Ok(PathBuf::from(std::ffi::OsString::from_wide(unsafe {
            std::slice::from_raw_parts(pointer, length)
        })))
    };
    // SAFETY: SHGetKnownFolderPath allocates with the COM task allocator.
    unsafe { CoTaskMemFree(pointer.cast()) };
    result
}
