#![allow(unsafe_code)]

//! Which kind of Windows this is.

use std::io;

use windows_sys::Win32::System::SystemInformation::{
    GetVersionExW, OSVERSIONINFOEXW, OSVERSIONINFOW,
};

/// `VER_NT_WORKSTATION`, `VER_NT_DOMAIN_CONTROLLER` or `VER_NT_SERVER`. Compatibility shims
/// change only the version numbers, never the product type.
pub(super) fn product_type() -> io::Result<u8> {
    let mut info = OSVERSIONINFOEXW {
        dwOSVersionInfoSize: size_of::<OSVERSIONINFOEXW>() as u32,
        ..Default::default()
    };
    // SAFETY: the extended structure, with its own size set, is what this call accepts in
    // place of the base one; it stays live for the call.
    if unsafe { GetVersionExW((&mut info as *mut OSVERSIONINFOEXW).cast::<OSVERSIONINFOW>()) } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(info.wProductType)
}
