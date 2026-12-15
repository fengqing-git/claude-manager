//! AppContainer identities: one per plugin, so that plugins cannot reach one another either, and
//! one for compiling. Without capabilities an AppContainer has no network, and reaches only
//! files and objects that grant it access by name or to all application packages.
#![allow(unsafe_code)]

use std::io;
use std::mem::size_of;

use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{CopySid, FreeSid, GetLengthSid, PSID};

/// `HRESULT_FROM_WIN32(ERROR_ALREADY_EXISTS)`.
const ALREADY_EXISTS: i32 = 0x8007_00B7_u32 as i32;

/// The SID of an AppContainer, copied out of the memory Windows gave it in.
pub(super) struct Container(Vec<usize>);

impl Container {
    /// The AppContainer `name`, made the first time it is needed.
    pub(super) fn open(name: &str, display: &str) -> io::Result<Self> {
        let wide_name = wide(name)?;
        let wide_display = wide(display)?;
        let mut sid: PSID = std::ptr::null_mut();
        // SAFETY: the strings are NUL-terminated, no capabilities are passed, and `sid` is valid
        // for the write.
        let status = unsafe {
            CreateAppContainerProfile(
                wide_name.as_ptr(),
                wide_display.as_ptr(),
                wide_display.as_ptr(),
                std::ptr::null(),
                0,
                &raw mut sid,
            )
        };
        if status == ALREADY_EXISTS {
            // SAFETY: as above.
            let status = unsafe {
                DeriveAppContainerSidFromAppContainerName(wide_name.as_ptr(), &raw mut sid)
            };
            if status < 0 {
                return Err(io::Error::from_raw_os_error(status));
            }
        } else if status < 0 {
            return Err(io::Error::from_raw_os_error(status));
        }
        let copied = Self::copy(sid);
        // SAFETY: both functions allocate the SID they return with the SID allocator.
        unsafe { FreeSid(sid) };
        copied
    }

    fn copy(sid: PSID) -> io::Result<Self> {
        if sid.is_null() {
            return Err(io::Error::other("no AppContainer SID"));
        }
        // SAFETY: `sid` is a valid SID returned by Windows.
        let length = unsafe { GetLengthSid(sid) };
        let mut data = vec![0usize; (length as usize).div_ceil(size_of::<usize>())];
        // SAFETY: the destination is aligned and has room for `length` bytes.
        if unsafe { CopySid(length, data.as_mut_ptr().cast(), sid) } == 0 {
            // SAFETY: reads this thread's last error.
            return Err(io::Error::from_raw_os_error(
                unsafe { GetLastError() } as i32
            ));
        }
        Ok(Self(data))
    }

    pub(super) fn sid(&self) -> PSID {
        self.0.as_ptr().cast_mut().cast()
    }
}

/// Deletes the AppContainer `name` and its folder and settings; one that is not there counts as
/// deleted. A failed delete can leave part of it, so it is tried a second time.
pub(super) fn delete(name: &str) -> io::Result<()> {
    let wide_name = wide(name)?;
    let mut status = 0;
    for _ in 0..2 {
        // SAFETY: the name is NUL-terminated.
        status = unsafe { DeleteAppContainerProfile(wide_name.as_ptr()) };
        if status >= 0 {
            return Ok(());
        }
    }
    Err(io::Error::from_raw_os_error(status))
}

/// The AppContainer of the plugin `slug`: AppContainer names are at most 64 characters, so the
/// slug goes in as a hash.
pub(super) fn plugin_name(slug: &str) -> String {
    let hash = crate::cache::sha256(slug.as_bytes());
    format!("ClaudeManager.Plugin.{}", &hash[..32])
}

pub(super) const COMPILER: &str = "ClaudeManager.PluginCompiler";

pub(super) fn wide(text: &str) -> io::Result<Vec<u16>> {
    if text.contains('\0') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a NUL in a name",
        ));
    }
    Ok(text.encode_utf16().chain(std::iter::once(0)).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plugin_names_fit_and_differ() {
        let a = plugin_name("example.notes");
        let b = plugin_name("example.notes2");
        assert_ne!(a, b);
        assert!(a.len() <= 64);
        assert!(a.chars().all(|c| c.is_ascii_alphanumeric() || c == '.'));
    }
}
