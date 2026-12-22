//! Reads who owns a folder and who may do what with it.
#![allow(unsafe_code)]

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::{
    ACCESS_ALLOWED_ACE, ACE_HEADER, ACL, DACL_SECURITY_INFORMATION, GetAce,
    OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
};

use super::windows_rules::Entry;
use crate::private_access::is_to_take_back;
use crate::windows::security::{current_sid, sid_string};

struct Descriptor(PSECURITY_DESCRIPTOR);

impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: GetSecurityInfo allocated it with LocalAlloc, and nothing uses it any more.
        unsafe { LocalFree(self.0) };
    }
}

/// The owner and the access list of an open file or folder; without a list, everyone may do
/// anything with it.
pub(super) fn access_list(file: &File) -> io::Result<(String, Option<Vec<Entry>>)> {
    let mut owner = null_mut();
    let mut list: *mut ACL = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the handle is live, was opened with READ_CONTROL, and every output is writable.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut list,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let _descriptor = Descriptor(descriptor);
    let owner = sid_string(owner)?;
    if list.is_null() {
        return Ok((owner, None));
    }
    // SAFETY: the list is part of the live descriptor.
    let count = unsafe { (*list).AceCount };
    let entries = (0..u32::from(count))
        .map(|index| read_entry(list, index))
        .collect::<io::Result<_>>()?;
    Ok((owner, Some(entries)))
}

fn read_entry(list: *const ACL, index: u32) -> io::Result<Entry> {
    let mut found: *mut c_void = null_mut();
    // SAFETY: the caller's list is live, and the index is below its count.
    if unsafe { GetAce(list, index, &mut found) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: every entry starts with its header.
    let header = unsafe { &*found.cast::<ACE_HEADER>() };
    let mut entry = Entry {
        kind: header.AceType,
        flags: header.AceFlags,
        mask: 0,
        sid: String::new(),
    };
    if entry.is_allowed() {
        if usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "the folder's access list is damaged",
            ));
        }
        // SAFETY: an entry of this kind and size holds a mask, and then a SID to its end.
        let allowed = unsafe { &*found.cast::<ACCESS_ALLOWED_ACE>() };
        entry.mask = allowed.Mask;
        entry.sid = sid_string((&raw const allowed.SidStart).cast_mut().cast())?;
    }
    Ok(entry)
}

/// Fails unless the file or folder is this user's, or was made by them as an administrator.
pub(super) fn check_owner(file: &File) -> io::Result<()> {
    let (owner, _) = access_list(file)?;
    is_to_take_back(&owner, &current_sid()?).map(drop)
}
