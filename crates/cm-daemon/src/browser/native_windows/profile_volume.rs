//! What Windows answers the browser core about a profile copy, asked the same way for
//! [`crate::browser::profile_check`].

#![allow(unsafe_code)]

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_FILES, GetLastError, INVALID_HANDLE_VALUE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, GetSecurityInfo, SE_FILE_OBJECT,
};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce,
    OWNER_SECURITY_INFORMATION, PSID,
};
use windows_sys::Win32::Storage::FileSystem::{
    BY_HANDLE_FILE_INFORMATION, CreateFileW, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_READ_ATTRIBUTES, FILE_READ_DATA, FILE_SHARE_DELETE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, FIND_FIRST_EX_LARGE_FETCH, FindClose, FindExInfoBasic,
    FindExSearchNameMatch, FindFirstFileExW, FindNextFileW, GetFileAttributesW,
    GetFileInformationByHandle, INVALID_FILE_ATTRIBUTES, OPEN_EXISTING, READ_CONTROL,
    WIN32_FIND_DATAW,
};

use super::super::profile_check::{
    self, Accounts, Ace, Listing, MAX_ENTRIES, Opened, Security, Volume,
};
use super::super::profile_check_report::{self, Tokens};
use super::profile_tokens::{capabilities, current_user, elevation};

/// Repeats the core's checks over the copy it just refused, and logs the first rule broken.
pub(super) async fn explain(profile: PathBuf, core_user: Option<String>) {
    let explained = tokio::task::spawn_blocking(move || {
        let root = cm_platform::without_verbatim_prefix(&profile);
        let daemon = current_user().ok();
        let user = core_user
            .as_deref()
            .or(daemon.as_deref())
            .unwrap_or_default();
        let capabilities = capabilities();
        let accounts = Accounts {
            user,
            daemon: daemon.as_deref(),
            capabilities: &capabilities,
        };
        let report = profile_check::check(&Win32, &root, &accounts);
        let (elevation, elevated) = elevation();
        profile_check_report::log(
            &report,
            &Tokens {
                core_user: core_user.as_deref(),
                daemon_user: daemon.as_deref(),
                elevation,
                elevated,
            },
        );
    })
    .await;
    if let Err(error) = explained {
        tracing::warn!(%error, "the browser profile check could not be repeated");
    }
}

/// The plain, non-verbatim spelling the core uses, so the same path limits apply.
struct Win32;

fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str().encode_wide().chain(Some(0)).collect()
}

fn last_error() -> u32 {
    // SAFETY: reads this thread's last error and has no other effect.
    unsafe { GetLastError() }
}

impl Volume for Win32 {
    fn attributes(&self, path: &Path) -> Result<u32, u32> {
        let name = wide(path);
        // SAFETY: name is NUL-terminated and outlives the call.
        let attributes = unsafe { GetFileAttributesW(name.as_ptr()) };
        if attributes == INVALID_FILE_ATTRIBUTES {
            Err(last_error())
        } else {
            Ok(attributes)
        }
    }

    fn open(&self, path: &Path) -> Result<Opened, u32> {
        let name = wide(path);
        // SAFETY: name is NUL-terminated and outlives the call; no template or attributes.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                FILE_READ_DATA | FILE_READ_ATTRIBUTES | READ_CONTROL,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null(),
                OPEN_EXISTING,
                FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(last_error());
        }
        // SAFETY: CreateFileW returned this new handle, which nothing else owns.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        let mut information = BY_HANDLE_FILE_INFORMATION::default();
        // SAFETY: the handle is live and information is a correctly sized output.
        if unsafe { GetFileInformationByHandle(handle.as_raw_handle(), &mut information) } == 0 {
            return Err(last_error());
        }
        Ok(Opened {
            attributes: information.dwFileAttributes,
            links: information.nNumberOfLinks,
            security: security(&handle),
        })
    }

    fn list(&self, directory: &Path) -> Listing {
        let pattern = wide(&directory.join("*"));
        let mut data = WIN32_FIND_DATAW::default();
        // SAFETY: pattern is NUL-terminated; data is the WIN32_FIND_DATAW the basic level fills.
        let find = unsafe {
            FindFirstFileExW(
                pattern.as_ptr(),
                FindExInfoBasic,
                (&raw mut data).cast(),
                FindExSearchNameMatch,
                null(),
                FIND_FIRST_EX_LARGE_FETCH,
            )
        };
        if find == INVALID_HANDLE_VALUE {
            let error = last_error();
            return Listing {
                entries: Vec::new(),
                error: (error != ERROR_FILE_NOT_FOUND && error != ERROR_NO_MORE_FILES)
                    .then_some(error),
            };
        }
        let mut entries = Vec::new();
        let mut error = None;
        while entries.len() < MAX_ENTRIES {
            let length = data
                .cFileName
                .iter()
                .position(|&unit| unit == 0)
                .unwrap_or(data.cFileName.len());
            let name = OsString::from_wide(&data.cFileName[..length]);
            if name != "." && name != ".." {
                entries.push((name, data.dwFileAttributes));
            }
            // SAFETY: find is the live search handle and data a writable WIN32_FIND_DATAW.
            if unsafe { FindNextFileW(find, &mut data) } == 0 {
                let last = last_error();
                if last != ERROR_NO_MORE_FILES {
                    error = Some(last);
                }
                break;
            }
        }
        // SAFETY: find is a live search handle closed exactly once.
        unsafe { FindClose(find) };
        Listing { entries, error }
    }
}

pub(super) struct LocalAllocation(pub(super) *mut core::ffi::c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // SAFETY: the pointer came from a LocalAlloc-based Windows API and is freed once.
        unsafe { LocalFree(self.0) };
    }
}

fn security(handle: &OwnedHandle) -> Result<Security, u32> {
    let mut owner: PSID = null_mut();
    let mut dacl: *mut ACL = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the handle has READ_CONTROL and every output pointer is writable.
    let status = unsafe {
        GetSecurityInfo(
            handle.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut dacl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(status);
    }
    let _descriptor = LocalAllocation(descriptor);
    let owner = if owner.is_null() {
        None
    } else {
        sid_string(owner)
    };
    let dacl = if dacl.is_null() {
        None
    } else {
        Some(entries(dacl)?)
    };
    Ok(Security { owner, dacl })
}

/// Every entry of a list held by a live security descriptor.
fn entries(acl: *mut ACL) -> Result<Vec<Ace>, u32> {
    // SAFETY: acl points into the descriptor its caller holds.
    let count = unsafe { (*acl).AceCount };
    let mut result = Vec::with_capacity(usize::from(count));
    for index in 0..u32::from(count) {
        let mut entry = null_mut();
        // SAFETY: Windows bounds-checks the index against this live list.
        if unsafe { GetAce(acl, index, &mut entry) } == 0 {
            return Err(last_error());
        }
        // SAFETY: every entry starts with an ACE_HEADER.
        let header = unsafe { &*entry.cast::<ACE_HEADER>() };
        let (mask, sid) = if header.AceType == 0 {
            // SAFETY: type 0 has the ACCESS_ALLOWED_ACE layout, its SID starting at SidStart.
            let allowed = unsafe { &*entry.cast::<ACCESS_ALLOWED_ACE>() };
            let sid = sid_string((&raw const allowed.SidStart).cast_mut().cast());
            (allowed.Mask, sid.unwrap_or_default())
        } else {
            (0, String::new())
        };
        result.push(Ace {
            kind: header.AceType,
            flags: header.AceFlags,
            mask,
            sid,
        });
    }
    Ok(result)
}

pub(super) fn sid_string(sid: PSID) -> Option<String> {
    let mut text = null_mut();
    // SAFETY: sid is a valid SID from Windows; text receives a LocalAlloc allocation.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return None;
    }
    let allocation = LocalAllocation(text.cast());
    let mut length = 0;
    // SAFETY: a SID string is NUL-terminated well within 256 units.
    while length < 256 && unsafe { *text.add(length) } != 0 {
        length += 1;
    }
    // SAFETY: the scan above stayed inside the allocation.
    let units = unsafe { std::slice::from_raw_parts(text, length) };
    let result = (length < 256).then(|| String::from_utf16_lossy(units));
    drop(allocation);
    result
}

#[cfg(test)]
#[path = "profile_volume_tests.rs"]
mod tests;
