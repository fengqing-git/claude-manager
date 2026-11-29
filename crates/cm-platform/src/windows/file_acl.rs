#![allow(unsafe_code)]

use super::security::{current_sid, sid_string, wide};
use std::fs::File;
use std::io;
use std::mem::size_of;
use std::os::windows::io::AsRawHandle;
use std::ptr::null_mut;
use windows_sys::Win32::Foundation::LocalFree;
use windows_sys::Win32::Security::Authorization::{GetSecurityInfo, SE_FILE_OBJECT};
use windows_sys::Win32::Security::*;
use windows_sys::Win32::System::Com::CoTaskMemFree;
use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};

use crate::account_policy::{allowed_browser_profile_ace, allowed_file_ace as allowed};

/// Who else may hold access to a file.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Policy {
    Private,
    Owned,
    /// `Owned`, plus the access Chromium itself grants its network sandbox in a profile.
    BrowserProfile,
}

pub(crate) fn check(file: &File, policy: Policy) -> io::Result<()> {
    let private = policy == Policy::Private;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_REPARSE_POINT,
        GetFileInformationByHandle,
    };
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the live handle and correctly sized output are valid for this query.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if information.dwFileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || (information.dwFileAttributes & FILE_ATTRIBUTE_DIRECTORY == 0
            && information.nNumberOfLinks != 1)
    {
        return Err(denied());
    }
    let mut owner = null_mut();
    let mut acl = null_mut();
    let mut descriptor = null_mut();
    // SAFETY: the live file handle and writable outputs follow GetSecurityInfo's contract.
    let result = unsafe {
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
    if result != 0 {
        return Err(io::Error::from_raw_os_error(result as i32));
    }
    struct Allocation(PSECURITY_DESCRIPTOR);
    impl Drop for Allocation {
        fn drop(&mut self) {
            // SAFETY: GetSecurityInfo returns a LocalAlloc allocation.
            unsafe { LocalFree(self.0) };
        }
    }
    let _allocation = Allocation(descriptor);
    let me = current_sid()?;
    let owner = sid_string(owner)?;
    if acl.is_null()
        || (owner != me && (private || !matches!(owner.as_str(), "S-1-5-18" | "S-1-5-32-544")))
    {
        return Err(denied());
    }
    let mut control = 0;
    let mut revision = 0;
    // SAFETY: the descriptor is held by allocation and both outputs are writable.
    if unsafe { GetSecurityDescriptorControl(descriptor, &mut control, &mut revision) } == 0 {
        return Err(io::Error::last_os_error());
    }
    if private && control & SE_DACL_PROTECTED == 0 {
        return Err(denied());
    }
    let guests = if private {
        Vec::new()
    } else {
        guest_sids(file, &me)?
    };
    let mut info = ACL_SIZE_INFORMATION::default();
    // SAFETY: the live descriptor contains the queried ACL; output has exact ABI size.
    if unsafe {
        GetAclInformation(
            acl,
            (&mut info as *mut ACL_SIZE_INFORMATION).cast(),
            size_of::<ACL_SIZE_INFORMATION>() as u32,
            AclSizeInformation,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if info.AceCount > 4096 {
        return Err(denied());
    }
    for index in 0..info.AceCount {
        let mut entry = null_mut();
        // SAFETY: Windows validates this bounded index into its ACL.
        if unsafe { GetAce(acl, index, &mut entry) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: every ACE begins with ACE_HEADER.
        let header = unsafe { &*entry.cast::<ACE_HEADER>() };
        if header.AceType == 0 {
            // SAFETY: this ACE type has ACCESS_ALLOWED_ACE layout, with an inline SID.
            let allow = unsafe { &*entry.cast::<ACCESS_ALLOWED_ACE>() };
            let sid = sid_string((&raw const allow.SidStart).cast_mut().cast())?;
            if !allowed(&sid, allow.Mask, &me, &guests, private)
                && !(policy == Policy::BrowserProfile
                    && allowed_browser_profile_ace(&sid, allow.Mask))
            {
                return Err(denied());
            }
        } else if header.AceType != 1 {
            return Err(denied());
        }
    }
    Ok(())
}

fn guest_sids(file: &File, me: &str) -> io::Result<Vec<String>> {
    let path = crate::folder::kernel_path(file)?;
    let mut root = null_mut();
    // SAFETY: fixed known-folder ID with the current user; output receives a COM allocation.
    let result = unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, null_mut(), &mut root) };
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    let mut len = 0;
    // SAFETY: successful known-folder query returns a terminated UTF-16 string.
    while len < 32768 && unsafe { *root.add(len) } != 0 {
        len += 1;
    }
    let result = if len == 32768 {
        Err(denied())
    } else {
        // SAFETY: bounded scan established the string's extent inside the allocation.
        String::from_utf16(unsafe { std::slice::from_raw_parts(root, len) })
            .map_err(io::Error::other)
    };
    // SAFETY: SHGetKnownFolderPath allocates through the COM allocator.
    unsafe { CoTaskMemFree(root.cast()) };
    let root = format!("{}\\dev.zoe.claude-manager", result?);
    let Some((account, kind)) = crate::account_policy::guest_path(&root, &path.to_string_lossy())
    else {
        return Ok(Vec::new());
    };
    let name = wide(std::ffi::OsStr::new(&crate::account_guest_name(
        me, account, kind,
    )))?;
    let mut sid = null_mut();
    // SAFETY: this computes a SID from a fixed account namespace without creating a profile.
    let result = unsafe {
        windows_sys::Win32::Security::Isolation::DeriveAppContainerSidFromAppContainerName(
            name.as_ptr(),
            &mut sid,
        )
    };
    if result < 0 {
        return Err(io::Error::from_raw_os_error(result));
    }
    let value = sid_string(sid);
    // SAFETY: DeriveAppContainerSidFromAppContainerName requires FreeSid.
    unsafe { FreeSid(sid) };
    let mut sids = vec![value?];
    sids.push(match kind {
        crate::AccountGuestKind::Linux => crate::windows_linux_account_sid(me, account),
    });
    Ok(sids)
}
fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "file owner or access policy is unsafe",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn set_acl(file: &File, sddl: &str, protected: bool) {
        let sddl = wide(std::ffi::OsStr::new(sddl)).expect("SDDL");
        let mut descriptor = null_mut();
        // SAFETY: the terminated descriptor text and output remain live for the call.
        assert_ne!(
            unsafe {
                windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut descriptor, null_mut())
            },
            0
        );
        let mut present = 0;
        let mut defaulted = 0;
        let mut acl = null_mut();
        // SAFETY: conversion created a valid descriptor and these outputs are writable.
        assert_ne!(
            unsafe {
                GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted)
            },
            0
        );
        // SAFETY: the test's handle has WRITE_DAC and acl belongs to the live descriptor.
        assert_eq!(
            unsafe {
                windows_sys::Win32::Security::Authorization::SetSecurityInfo(
                    file.as_raw_handle(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION
                        | if protected {
                            PROTECTED_DACL_SECURITY_INFORMATION
                        } else {
                            UNPROTECTED_DACL_SECURITY_INFORMATION
                        },
                    null_mut(),
                    null_mut(),
                    acl,
                    null_mut(),
                )
            },
            0
        );
        // SAFETY: descriptor is a LocalAlloc allocation returned above.
        unsafe { LocalFree(descriptor) };
    }
    #[test]
    fn private_acl_requires_protection_but_owned_files_allow_public_read() {
        use std::os::windows::fs::OpenOptionsExt;
        // As every program starts, so files made here are the person's even when elevated.
        crate::own_new_files().expect("default owner");
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("file");
        std::fs::write(&path, b"test").expect("test file");
        let file = std::fs::OpenOptions::new()
            .access_mode(0x0002_0000 | 0x0004_0000 | 0x80)
            .custom_flags(0x0020_0000)
            .open(&path)
            .expect("ACL handle");
        let me = current_sid().expect("SID");
        set_acl(&file, &format!("D:P(A;;GA;;;{me})"), true);
        assert!(check(&file, Policy::Private).is_ok());
        set_acl(&file, &format!("D:(A;;GA;;;{me})"), false);
        assert!(check(&file, Policy::Private).is_err());
        set_acl(&file, &format!("D:P(A;;GA;;;{me})(A;;GR;;;WD)"), true);
        assert!(check(&file, Policy::Owned).is_ok());
        assert!(check(&file, Policy::Private).is_err());
        set_acl(&file, &format!("D:P(A;;GA;;;{me})(A;;GW;;;WD)"), true);
        assert!(check(&file, Policy::Owned).is_err());
        assert!(check(&file, Policy::BrowserProfile).is_err());
        let sandbox = "S-1-15-3-1024-1528657515-1944437972-2795272136-1227674495-293963776-353393192-4060142787-1908764039";
        set_acl(
            &file,
            &format!("D:P(A;;GA;;;{me})(A;;0x1301bf;;;{sandbox})"),
            true,
        );
        assert!(check(&file, Policy::BrowserProfile).is_ok());
        assert!(check(&file, Policy::Owned).is_err());
        set_acl(
            &file,
            &format!("D:P(A;;GA;;;{me})(A;;GA;;;{sandbox})"),
            true,
        );
        assert!(check(&file, Policy::BrowserProfile).is_err());
        set_acl(&file, &format!("D:P(A;;GA;;;{me})"), true);
    }

    #[test]
    fn files_below_a_private_folder_can_inherit_what_the_folder_grants_later() {
        use std::os::windows::fs::OpenOptionsExt;
        // As every program starts, so files made here are the person's even when elevated.
        crate::own_new_files().expect("default owner");
        let directory = tempfile::tempdir().expect("temporary directory");
        let root = directory.path().join("root");
        crate::create_private_dir(&root).expect("private root");
        let inner = root.join("inner");
        crate::create_private_dir(&inner).expect("private folder");
        let path = inner.join("file");
        std::fs::write(&path, b"test").expect("test file");
        let open = |path: &std::path::Path| {
            std::fs::OpenOptions::new()
                .access_mode(0x0002_0000 | 0x0004_0000 | 0x80)
                .custom_flags(0x0020_0000 | 0x0200_0000)
                .open(path)
                .expect("ACL handle")
        };
        let me = current_sid().expect("SID");
        set_acl(&open(&path), &format!("D:P(A;;GA;;;{me})"), true);
        assert!(check(&open(&path), Policy::Private).is_ok());

        crate::inherit_private_access(&root).expect("inherit");
        assert!(
            check(&open(&root), Policy::Private).is_ok(),
            "the top stays private"
        );
        assert!(
            check(&open(&path), Policy::Private).is_err(),
            "no list of its own"
        );
        assert!(check(&open(&path), Policy::Owned).is_ok());

        let sandbox = "S-1-15-3-1024-1528657515-1944437972-2795272136-1227674495-293963776-353393192-4060142787-1908764039";
        let grant = wide(std::ffi::OsStr::new(&format!(
            "D:(A;OICI;GA;;;{me})(A;OICI;0x1301bf;;;{sandbox})"
        )))
        .expect("SDDL");
        let mut descriptor = null_mut();
        // SAFETY: the terminated descriptor text and output remain live for the call.
        assert_ne!(
            unsafe {
                windows_sys::Win32::Security::Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW(
                    grant.as_ptr(),
                    1,
                    &mut descriptor,
                    null_mut(),
                )
            },
            0
        );
        let mut present = 0;
        let mut defaulted = 0;
        let mut acl = null_mut();
        // SAFETY: descriptor is live and all outputs are writable.
        assert_ne!(
            unsafe {
                GetSecurityDescriptorDacl(descriptor, &mut present, &mut acl, &mut defaulted)
            },
            0
        );
        let name = wide(inner.as_os_str()).expect("path");
        // SAFETY: name and acl are live; this is how Chromium grants its sandbox a folder.
        assert_eq!(
            unsafe {
                windows_sys::Win32::Security::Authorization::SetNamedSecurityInfoW(
                    name.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    null_mut(),
                    null_mut(),
                    acl,
                    null_mut(),
                )
            },
            0
        );
        // SAFETY: descriptor is a LocalAlloc allocation returned above.
        unsafe { LocalFree(descriptor) };
        assert!(
            check(&open(&path), Policy::Owned).is_err(),
            "the folder's new grant reached the file"
        );
        assert!(check(&open(&path), Policy::BrowserProfile).is_ok());
    }

    #[test]
    fn other_users_may_read_but_only_the_exact_guest_may_write() {
        let me = "owner";
        assert!(allowed("everyone", 0x00120089, me, &[], false));
        assert!(!allowed("everyone", 0x00120089, me, &[], true));
        for access in [
            2, 4, 0x10, 0x40, 0x100, 0x10000, 0x40000, 0x80000, 0x40000000, 0x10000000,
        ] {
            assert!(!allowed("other", access, me, &["guest".to_owned()], false));
            assert!(allowed("guest", access, me, &["guest".to_owned()], false));
            assert!(!allowed("guest", access, me, &["guest".to_owned()], true));
        }
    }
}
