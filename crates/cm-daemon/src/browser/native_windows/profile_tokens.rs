//! The tokens around a repeated profile check: who the core and the daemon run as, how
//! elevated the daemon is, and the capability SIDs the log may name.

#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, BorrowedHandle, FromRawHandle, OwnedHandle};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::HANDLE;
use windows_sys::Win32::Security::{
    DeriveCapabilitySidsFromName, GetTokenInformation, PSID, TOKEN_ELEVATION, TOKEN_QUERY,
    TOKEN_USER, TokenElevation, TokenElevationType, TokenUser,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::profile_volume::{LocalAllocation, sid_string};

/// Capabilities Chromium and Windows grant in user folders, so the log can name them.
pub(super) const CAPABILITIES: [&str; 17] = [
    "lpacChromeNetworkSandbox",
    "lpacChromeInstallFiles",
    "chromeInstallFiles",
    "lpacMediaFoundationCdmData",
    "mediaFoundationCdmFiles",
    "lpacCom",
    "lpacCryptoServices",
    "lpacIdentityServices",
    "lpacAppExperience",
    "lpacInstrumentation",
    "lpacPnpNotifications",
    "lpacServicesManagement",
    "lpacSessionManagement",
    "lpacEnterprisePolicyChangeNotifications",
    "lpacWebPlatform",
    "lpacPayments",
    "registryRead",
];

fn open_token(process: HANDLE) -> io::Result<OwnedHandle> {
    let mut token = null_mut();
    // SAFETY: process is a live process handle; token receives one new handle.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: OpenProcessToken returned this new handle, which nothing else owns.
    Ok(unsafe { OwnedHandle::from_raw_handle(token) })
}

fn token_user(token: &OwnedHandle) -> io::Result<String> {
    let mut needed = 0;
    // SAFETY: the documented size query, with no output buffer.
    unsafe { GetTokenInformation(token.as_raw_handle(), TokenUser, null_mut(), 0, &mut needed) };
    if !(size_of::<TOKEN_USER>()..=65536).contains(&(needed as usize)) {
        return Err(io::Error::last_os_error());
    }
    let mut data = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    // SAFETY: data is aligned for TOKEN_USER and has at least needed writable bytes.
    if unsafe {
        GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            data.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the successful query above initialized a TOKEN_USER and the SID it points to.
    let sid = unsafe { &*data.as_ptr().cast::<TOKEN_USER>() }.User.Sid;
    sid_string(sid).ok_or_else(io::Error::last_os_error)
}

/// The TokenUser of a running (or exited, still open) process.
pub(super) fn process_user(process: BorrowedHandle<'_>) -> io::Result<String> {
    token_user(&open_token(process.as_raw_handle())?)
}

pub(super) fn current_user() -> io::Result<String> {
    // SAFETY: the pseudo handle names this process and is never closed.
    token_user(&open_token(unsafe { GetCurrentProcess() })?)
}

/// This process's TokenElevationType and TokenElevation.
pub(super) fn elevation() -> (&'static str, &'static str) {
    // SAFETY: the pseudo handle names this process and is never closed.
    let Ok(token) = open_token(unsafe { GetCurrentProcess() }) else {
        return ("unknown", "unknown");
    };
    let mut kind = 0i32;
    let mut elevation = TOKEN_ELEVATION::default();
    let mut returned = 0;
    // SAFETY: both outputs are exactly the size given and the token has TOKEN_QUERY.
    let (kind_known, elevation_known) = unsafe {
        (
            GetTokenInformation(
                token.as_raw_handle(),
                TokenElevationType,
                (&raw mut kind).cast(),
                size_of::<i32>() as u32,
                &mut returned,
            ) != 0,
            GetTokenInformation(
                token.as_raw_handle(),
                TokenElevation,
                (&raw mut elevation).cast(),
                size_of::<TOKEN_ELEVATION>() as u32,
                &mut returned,
            ) != 0,
        )
    };
    let kind = match (kind_known, kind) {
        (true, 1) => "default",
        (true, 2) => "full",
        (true, 3) => "limited",
        _ => "unknown",
    };
    let elevated = match (elevation_known, elevation.TokenIsElevated) {
        (true, 0) => "no",
        (true, _) => "yes",
        _ => "unknown",
    };
    (kind, elevated)
}

pub(super) fn capabilities() -> Vec<(&'static str, String)> {
    CAPABILITIES
        .iter()
        .filter_map(|name| capability_sid(name).map(|sid| (*name, sid)))
        .collect()
}

pub(super) fn capability_sid(name: &str) -> Option<String> {
    let name: Vec<u16> = OsStr::new(name).encode_wide().chain(Some(0)).collect();
    let mut groups: *mut PSID = null_mut();
    let mut group_count = 0;
    let mut sids: *mut PSID = null_mut();
    let mut sid_count = 0;
    // SAFETY: name is NUL-terminated; the outputs receive LocalAlloc arrays of LocalAlloc SIDs.
    if unsafe {
        DeriveCapabilitySidsFromName(
            name.as_ptr(),
            &mut groups,
            &mut group_count,
            &mut sids,
            &mut sid_count,
        )
    } == 0
    {
        return None;
    }
    let free = |array: *mut PSID, count: u32| {
        if array.is_null() {
            return;
        }
        for index in 0..count as usize {
            // SAFETY: each of the count entries is a SID Windows allocated for this call.
            drop(LocalAllocation(unsafe { *array.add(index) }));
        }
        drop(LocalAllocation(array.cast()));
    };
    let result = if sid_count > 0 && !sids.is_null() {
        // SAFETY: a non-empty array holds at least one valid SID.
        sid_string(unsafe { *sids })
    } else {
        None
    };
    free(groups, group_count);
    free(sids, sid_count);
    result
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::AsHandle;

    use super::super::super::profile_check::NETWORK_SANDBOX;
    use super::*;

    #[test]
    fn tokens_and_capabilities_are_read_from_windows() {
        let me = current_user().unwrap();
        assert!(me.starts_with("S-1-5-"));
        // SAFETY: the pseudo handle names this process and stays valid for the borrow.
        let this = unsafe { BorrowedHandle::borrow_raw(GetCurrentProcess()) };
        assert_eq!(process_user(this).unwrap(), me);
        let (kind, elevated) = elevation();
        assert!(["default", "full", "limited"].contains(&kind), "{kind}");
        assert!(["yes", "no"].contains(&elevated), "{elevated}");
        assert_eq!(
            capability_sid("lpacChromeNetworkSandbox").as_deref(),
            Some(NETWORK_SANDBOX)
        );
        assert!(capabilities().len() == CAPABILITIES.len());
        let file = tempfile::tempfile().unwrap();
        assert!(process_user(file.as_handle()).is_err());
    }
}
