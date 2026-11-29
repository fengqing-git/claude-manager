#![allow(unsafe_code)]

//! The helper's local account itself, through the local SAM.

use std::ffi::OsStr;
use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::ERROR_MEMBER_IN_ALIAS;
use windows_sys::Win32::NetworkManagement::NetManagement::{
    LOCALGROUP_MEMBERS_INFO_0, LOCALGROUP_USERS_INFO_0, MAX_PREFERRED_LENGTH, NERR_GroupExists,
    NERR_Success, NERR_UserExists, NERR_UserNotFound, NetApiBufferFree, NetLocalGroupAddMembers,
    NetUserAdd, NetUserDel, NetUserGetInfo, NetUserGetLocalGroups, NetUserSetInfo, USER_INFO_1,
    USER_INFO_1007, USER_INFO_1008,
};
use zeroize::Zeroizing;

use crate::helper_account_policy::{REQUIRED_FLAGS, USER_PRIV_USER};
use crate::s4u_policy::USERS;
use crate::windows::{container::Sid, files::wide};

/// Longest comment or group name read back; ours are far shorter.
const MAX_COMMENT: usize = 256;
const MAX_GROUPS: u32 = 256;

pub(super) struct Info {
    pub(super) flags: u32,
    pub(super) privilege: u32,
    pub(super) comment: String,
}

fn check(status: u32) -> io::Result<()> {
    if status == NERR_Success {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

pub(super) fn is_missing(error: &io::Error) -> bool {
    error.raw_os_error() == Some(NERR_UserNotFound as i32)
}

/// Creates the plain user `name` with `password` (NUL-terminated) and `comment`; `false` when
/// the name is already taken by an account or group.
pub(super) fn add(name: &str, password: &Zeroizing<Vec<u16>>, comment: &str) -> io::Result<bool> {
    if password.last() != Some(&0) {
        return Err(io::Error::other("helper password is not terminated"));
    }
    let mut name = wide(OsStr::new(name))?;
    let mut comment = wide(OsStr::new(comment))?;
    let info = USER_INFO_1 {
        usri1_name: name.as_mut_ptr(),
        // NetUserAdd only reads the password.
        usri1_password: password.as_ptr().cast_mut(),
        usri1_password_age: 0,
        usri1_priv: USER_PRIV_USER,
        usri1_home_dir: null_mut(),
        usri1_comment: comment.as_mut_ptr(),
        usri1_flags: REQUIRED_FLAGS,
        usri1_script_path: null_mut(),
    };
    let mut parameter = 0;
    // SAFETY: every string in `info` is terminated and stays live for the call.
    let status = unsafe {
        NetUserAdd(
            null(),
            1,
            (&info as *const USER_INFO_1).cast(),
            &mut parameter,
        )
    };
    if status == NERR_UserExists || status == NERR_GroupExists {
        return Ok(false);
    }
    check(status).map(|()| true)
}

/// The account's flags, privilege level and comment.
pub(super) fn info(name: &str) -> io::Result<Info> {
    let name = wide(OsStr::new(name))?;
    let mut buffer = null_mut();
    // SAFETY: the terminated name stays live; NetUserGetInfo allocates the output.
    check(unsafe { NetUserGetInfo(null(), name.as_ptr(), 1, &mut buffer) })?;
    if buffer.is_null() {
        return Err(io::Error::other("helper account information is missing"));
    }
    // SAFETY: a successful level-1 query returns one USER_INFO_1 in this buffer.
    let found = unsafe { *buffer.cast::<USER_INFO_1>() };
    let comment = terminated(found.usri1_comment);
    // SAFETY: NetUserGetInfo allocated this buffer; everything needed was copied out of it.
    unsafe { NetApiBufferFree(buffer.cast()) };
    Ok(Info {
        flags: found.usri1_flags,
        privilege: found.usri1_priv,
        comment: comment?,
    })
}

/// A bounded copy of a string inside a NetAPI buffer; an empty pointer is an empty string.
fn terminated(value: *const u16) -> io::Result<String> {
    if value.is_null() {
        return Ok(String::new());
    }
    let mut length = 0;
    // SAFETY: NetAPI strings are terminated; the scan stops at the bound.
    while length <= MAX_COMMENT && unsafe { *value.add(length) } != 0 {
        length += 1;
    }
    if length > MAX_COMMENT {
        return Err(io::Error::other("helper account comment exceeds limit"));
    }
    // SAFETY: the bounded scan established the string's extent.
    String::from_utf16(unsafe { std::slice::from_raw_parts(value, length) })
        .map_err(|_| io::Error::other("helper account comment is not text"))
}

pub(super) fn set_flags(name: &str, flags: u32) -> io::Result<()> {
    let name = wide(OsStr::new(name))?;
    let info = USER_INFO_1008 {
        usri1008_flags: flags,
    };
    let mut parameter = 0;
    // SAFETY: the terminated name and the level-1008 structure stay live for the call.
    check(unsafe {
        NetUserSetInfo(
            null(),
            name.as_ptr(),
            1008,
            (&info as *const USER_INFO_1008).cast(),
            &mut parameter,
        )
    })
}

pub(super) fn set_comment(name: &str, comment: &str) -> io::Result<()> {
    let name = wide(OsStr::new(name))?;
    let mut comment = wide(OsStr::new(comment))?;
    let info = USER_INFO_1007 {
        usri1007_comment: comment.as_mut_ptr(),
    };
    let mut parameter = 0;
    // SAFETY: the terminated name and comment stay live for the call.
    check(unsafe {
        NetUserSetInfo(
            null(),
            name.as_ptr(),
            1007,
            (&info as *const USER_INFO_1007).cast(),
            &mut parameter,
        )
    })
}

/// The SIDs of the local groups the account itself is in, without groups that reach it only
/// through another group.
pub(super) fn direct_groups(name: &str) -> io::Result<Vec<String>> {
    let wide_name = wide(OsStr::new(name))?;
    let mut buffer = null_mut();
    let mut read = 0;
    let mut total = 0;
    // SAFETY: the terminated name and outputs stay live; flags 0 leaves out indirect groups.
    check(unsafe {
        NetUserGetLocalGroups(
            null(),
            wide_name.as_ptr(),
            0,
            0,
            &mut buffer,
            MAX_PREFERRED_LENGTH,
            &mut read,
            &mut total,
        )
    })?;
    let names = group_names(buffer, read, total);
    if !buffer.is_null() {
        // SAFETY: NetUserGetLocalGroups allocated this buffer; the names were copied out.
        unsafe { NetApiBufferFree(buffer.cast()) };
    }
    names?
        .iter()
        .map(|group| super::super::account::sid_of(group).map(|(sid, _)| sid))
        .collect()
}

fn group_names(buffer: *mut u8, read: u32, total: u32) -> io::Result<Vec<String>> {
    if read != total || read > MAX_GROUPS {
        return Err(io::Error::other("helper account group list is incomplete"));
    }
    if read > 0 && buffer.is_null() {
        return Err(io::Error::other("helper account group list is missing"));
    }
    (0..read as usize)
        .map(|index| {
            // SAFETY: a successful level-0 query returns `read` entries in this buffer.
            let entry = unsafe { *buffer.cast::<LOCALGROUP_USERS_INFO_0>().add(index) };
            terminated(entry.lgrui0_name)
        })
        .collect()
}

/// Adds the account to the local Users group, whose name depends on the Windows language.
pub(super) fn join_users(sid: &Sid) -> io::Result<()> {
    let (group, _, _) = super::super::account::lookup(&Sid::text(USERS)?)?;
    let group = wide(OsStr::new(&group))?;
    let member = LOCALGROUP_MEMBERS_INFO_0 {
        lgrmi0_sid: sid.pointer(),
    };
    // SAFETY: the group name, the member and its SID stay live for the call.
    let status = unsafe {
        NetLocalGroupAddMembers(
            null(),
            group.as_ptr(),
            0,
            (&member as *const LOCALGROUP_MEMBERS_INFO_0).cast(),
            1,
        )
    };
    if status == ERROR_MEMBER_IN_ALIAS {
        return Ok(());
    }
    check(status)
}

/// Deletes the account; one that is already gone is fine.
pub(super) fn delete(name: &str) -> io::Result<()> {
    let name = wide(OsStr::new(name))?;
    // SAFETY: the terminated name stays live for the call.
    let status = unsafe { NetUserDel(null(), name.as_ptr()) };
    if status == NERR_UserNotFound {
        return Ok(());
    }
    check(status)
}
