#![allow(unsafe_code)]

use std::ffi::c_void;
use std::fs::File;
use std::io;
use std::os::windows::io::{AsRawHandle, FromRawHandle};
use std::path::Path;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::Security::Authorization::*;
use windows_sys::Win32::Security::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::SystemServices::{ACCESS_ALLOWED_ACE_TYPE, ACCESS_DENIED_ACE_TYPE};

use crate::linux_location_policy::{Access, Entry};

pub(super) struct Descriptor(pub(super) PSECURITY_DESCRIPTOR);
impl Descriptor {
    pub(super) fn parse(value: &str) -> io::Result<Self> {
        let text = super::files::wide(std::ffi::OsStr::new(value))?;
        let mut pointer = null_mut();
        // SAFETY: text is NUL-terminated and output is initialized.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                text.as_ptr(),
                1,
                &mut pointer,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(pointer))
    }
    pub(super) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.0,
            bInheritHandle: 0,
        }
    }
}
impl Drop for Descriptor {
    fn drop(&mut self) {
        // SAFETY: conversion returned a LocalAlloc-owned descriptor.
        unsafe { LocalFree(self.0) };
    }
}

pub(super) fn writable_handle(path: &Path, directory: bool) -> io::Result<File> {
    acl_handle(
        path,
        directory,
        FILE_GENERIC_READ | READ_CONTROL | WRITE_DAC | WRITE_OWNER,
    )
}

/// Opens the root of a drive only to judge it. Nobody can rename a root, and what is asked for
/// here can't be blocked by a program that has it open.
pub(super) fn drive_handle(root: &Path) -> io::Result<File> {
    acl_handle(root, true, READ_CONTROL | FILE_READ_ATTRIBUTES)
}

fn acl_handle(path: &Path, directory: bool, access: u32) -> io::Result<File> {
    let name = super::files::wide(path.as_os_str())?;
    // SAFETY: the path is terminated; no reparse point or renamed object is followed.
    let handle = unsafe {
        CreateFileW(
            name.as_ptr(),
            access,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            FILE_FLAG_OPEN_REPARSE_POINT
                | if directory {
                    FILE_FLAG_BACKUP_SEMANTICS
                } else {
                    0
                },
            null_mut(),
        )
    };
    if handle == INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: successful creation transferred the owned handle.
    let file = unsafe { File::from_raw_handle(handle) };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: output has its documented size and file remains live.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if info.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (!directory && info.nNumberOfLinks != 1)
        || file.metadata()?.is_dir() != directory
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "unsafe ACL target",
        ));
    }
    Ok(file)
}

pub(super) fn grant(
    file: &File,
    sid: PSID,
    access: u32,
    inherit: bool,
    owner: Option<&str>,
) -> io::Result<()> {
    update_grant(file, sid, access, GRANT_ACCESS, inherit, owner, None)
}

/// Gives `sid` exactly `access` to the file or folder itself, in place of any it had.
pub(super) fn replace_grant(file: &File, sid: PSID, access: u32, owner: &str) -> io::Result<()> {
    update_grant(file, sid, access, SET_ACCESS, false, Some(owner), None)
}

pub(super) fn migrate_linux_guest(
    file: &File,
    legacy: PSID,
    sid: PSID,
    access: u32,
    owner: &str,
) -> io::Result<()> {
    update_grant(
        file,
        sid,
        access,
        GRANT_ACCESS,
        false,
        Some(owner),
        Some(legacy),
    )
}

fn update_grant(
    file: &File,
    sid: PSID,
    access: u32,
    mode: ACCESS_MODE,
    inherit: bool,
    owner: Option<&str>,
    legacy: Option<PSID>,
) -> io::Result<()> {
    let mut existing = null_mut();
    let mut descriptor = null_mut();
    let mut actual_owner = null_mut();
    // SAFETY: file has READ_CONTROL and each output is writable.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | OWNER_SECURITY_INFORMATION,
            &mut actual_owner,
            null_mut(),
            &mut existing,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let original = Descriptor(descriptor);
    if let Some(owner) = owner
        && super::identity::sid_text(actual_owner)? != owner
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "ACL target has a different owner",
        ));
    }
    let filtered = legacy
        .map(|legacy| without_legacy_allow(existing, legacy))
        .transpose()?;
    let existing = filtered
        .as_ref()
        .map_or(existing, |(acl, _)| acl.as_ptr().cast_mut().cast());
    let entry = EXPLICIT_ACCESS_W {
        grfAccessPermissions: access,
        grfAccessMode: mode,
        grfInheritance: if inherit {
            SUB_CONTAINERS_AND_OBJECTS_INHERIT
        } else {
            NO_INHERITANCE
        },
        Trustee: TRUSTEE_W {
            TrusteeForm: TRUSTEE_IS_SID,
            TrusteeType: TRUSTEE_IS_UNKNOWN,
            ptstrName: sid.cast(),
            ..Default::default()
        },
    };
    let mut updated = null_mut();
    // SAFETY: existing ACL and SID remain valid while this function builds a copy.
    let status = unsafe { SetEntriesInAclW(1, &entry, existing, &mut updated) };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let allocation = Local(updated.cast());
    // SAFETY: the handle has WRITE_DAC and updated points to a valid owned ACL.
    let status = unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            updated,
            null(),
        )
    };
    drop((allocation, original));
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    if let Some(legacy) = legacy {
        require_legacy_removed(file, legacy)?;
    }
    Ok(())
}

fn without_legacy_allow(acl: *mut ACL, legacy: PSID) -> io::Result<(Vec<usize>, bool)> {
    if acl.is_null() {
        return Err(io::Error::other("guest storage DACL is missing"));
    }
    let legacy = super::identity::sid_text(legacy)?;
    // SAFETY: GetSecurityInfo returned this complete ACL allocation.
    let bytes = usize::from(unsafe { (*acl).AclSize });
    if bytes < size_of::<ACL>() {
        return Err(io::Error::other("guest storage DACL is truncated"));
    }
    let mut copy = vec![0usize; bytes.div_ceil(size_of::<usize>())];
    // SAFETY: the aligned copy has at least AclSize bytes; the original is still pinned.
    unsafe { std::ptr::copy_nonoverlapping(acl.cast::<u8>(), copy.as_mut_ptr().cast(), bytes) };
    let acl: *mut ACL = copy.as_mut_ptr().cast();
    let mut removed = false;
    // SAFETY: the complete copied ACL includes this count and all of its ACEs.
    for index in (0..unsafe { (*acl).AceCount }).rev() {
        let mut pointer = null_mut();
        // SAFETY: reverse iteration keeps all not-yet-visited indexes valid after deletion.
        if unsafe { GetAce(acl, u32::from(index), &mut pointer) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: GetAce returned a valid ACE header in the copied ACL.
        let header = unsafe { &*pointer.cast::<ACE_HEADER>() };
        if header.AceType != 0 {
            continue;
        }
        if usize::from(header.AceSize) < size_of::<ACCESS_ALLOWED_ACE>() {
            return Err(io::Error::other("guest storage allow ACE is truncated"));
        }
        // SAFETY: the checked allow ACE contains its SID start.
        let allowed = unsafe { &*pointer.cast::<ACCESS_ALLOWED_ACE>() };
        let sid = std::ptr::addr_of!(allowed.SidStart).cast_mut().cast();
        if crate::linux_acl_policy::removes_legacy_allow(
            header.AceType,
            &super::identity::sid_text(sid)?,
            &legacy,
        ) {
            // SAFETY: the index identifies only this account's old allow ACE in the private copy.
            if unsafe { DeleteAce(acl, u32::from(index)) } == 0 {
                return Err(io::Error::last_os_error());
            }
            removed = true;
        }
    }
    Ok((copy, removed))
}

fn require_legacy_removed(file: &File, legacy: PSID) -> io::Result<()> {
    let mut acl = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the same pinned file has READ_CONTROL and both outputs are live.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let _descriptor = Descriptor(descriptor);
    if without_legacy_allow(acl, legacy)?.1 {
        return Err(io::Error::other(
            "legacy guest allow ACE remains after migration",
        ));
    }
    Ok(())
}

pub(super) fn low_integrity(file: &File) -> io::Result<()> {
    let descriptor = Descriptor::parse("S:(ML;OICI;NW;;;LW)")?;
    let mut present = 0;
    let mut defaulted = 0;
    let mut acl = null_mut();
    // SAFETY: the descriptor is live and each output is initialized.
    if unsafe { GetSecurityDescriptorSacl(descriptor.0, &mut present, &mut acl, &mut defaulted) }
        == 0
        || present == 0
    {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: LABEL_SECURITY_INFORMATION sets only the known low mandatory label.
    let status = unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            LABEL_SECURITY_INFORMATION,
            null_mut(),
            null_mut(),
            null(),
            acl,
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(status as i32))
    }
}

struct Local(*mut c_void);
impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: SetEntriesInAclW allocated this ACL with LocalAlloc.
        unsafe { LocalFree(self.0) };
    }
}

pub(super) fn owner(file: &File) -> io::Result<String> {
    let mut owner = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the file is held for READ_CONTROL and both outputs are initialized.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let _descriptor = Descriptor(descriptor);
    super::identity::sid_text(owner)
}

/// The owner and DACL of an open file or folder, for `linux_location_policy` to judge.
pub(super) fn read_access(file: &File) -> io::Result<Access> {
    let mut owner = null_mut();
    let mut acl = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the file is held for READ_CONTROL and every output is writable.
    let status = unsafe {
        GetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            &mut acl,
            null_mut(),
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let descriptor = Descriptor(descriptor);
    let mut control = 0;
    let mut revision = 0;
    // SAFETY: the descriptor is live and both outputs are writable.
    if unsafe { GetSecurityDescriptorControl(descriptor.0, &mut control, &mut revision) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let entries = if acl.is_null() {
        None
    } else {
        // SAFETY: GetSecurityInfo returned this complete ACL, which lives as long as descriptor.
        let count = unsafe { (*acl).AceCount };
        Some(
            (0..count)
                .map(|index| read_entry(acl, index))
                .collect::<io::Result<_>>()?,
        )
    };
    Ok(Access {
        owner: super::identity::sid_text(owner)?,
        is_protected: control & SE_DACL_PROTECTED != 0,
        entries,
    })
}

fn read_entry(acl: *const ACL, index: u16) -> io::Result<Entry> {
    let mut pointer = null_mut();
    // SAFETY: the caller's ACL is live and the index is below its entry count.
    if unsafe { GetAce(acl, u32::from(index), &mut pointer) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: GetAce returned a valid entry, and every entry starts with its header.
    let header = unsafe { &*pointer.cast::<ACE_HEADER>() };
    match u32::from(header.AceType) {
        ACCESS_ALLOWED_ACE_TYPE
            if usize::from(header.AceSize) >= size_of::<ACCESS_ALLOWED_ACE>() =>
        {
            // SAFETY: the entry's kind and size were just checked.
            let allowed = unsafe { &*pointer.cast::<ACCESS_ALLOWED_ACE>() };
            Ok(Entry::Allow {
                sid: super::identity::sid_text(
                    std::ptr::addr_of!(allowed.SidStart).cast_mut().cast(),
                )?,
                mask: allowed.Mask,
                is_inherit_only: u32::from(header.AceFlags) & INHERIT_ONLY_ACE != 0,
            })
        }
        ACCESS_DENIED_ACE_TYPE => Ok(Entry::Deny),
        _ => Ok(Entry::Other),
    }
}
