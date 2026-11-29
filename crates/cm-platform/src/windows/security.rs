#![allow(unsafe_code)]

use std::ffi::{OsStr, c_void};
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SE_FILE_OBJECT, SetNamedSecurityInfoW, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    ACL, ACL_REVISION, DACL_SECURITY_INFORMATION, GetSecurityDescriptorDacl, GetTokenInformation,
    InitializeAcl, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser, UNPROTECTED_DACL_SECURITY_INFORMATION,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

pub(crate) fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut value: Vec<u16> = value.encode_wide().take(32768).collect();
    if value.len() == 32768 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "Windows name exceeds 32767 UTF-16 units",
        ));
    }
    if value.contains(&0) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "embedded NUL"));
    }
    value.push(0);
    Ok(value)
}

pub(crate) fn owned(handle: HANDLE) -> io::Result<OwnedHandle> {
    if handle.is_null() || handle == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: a successful Win32 call transferred this newly allocated handle to us.
    Ok(unsafe { OwnedHandle::from_raw_handle(handle) })
}

pub(crate) fn process_sid(process: HANDLE) -> io::Result<String> {
    let mut token = null_mut();
    // SAFETY: process is live and token points to initialized storage for one handle.
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    token_sid(owned(token)?.as_raw_handle())
}

pub(crate) fn current_sid() -> io::Result<String> {
    // SAFETY: the pseudo handle is valid for the current process and is never closed.
    process_sid(unsafe { GetCurrentProcess() })
}

pub(crate) fn token_sid(token: HANDLE) -> io::Result<String> {
    let data = token_user(token)?;
    // SAFETY: token_user returns a buffer that a successful TokenUser query initialized.
    sid_string(unsafe { &*data.as_ptr().cast::<TOKEN_USER>() }.User.Sid)
}

/// The token's TOKEN_USER, in a buffer aligned for it and owning the SID it points to.
pub(super) fn token_user(token: HANDLE) -> io::Result<Vec<usize>> {
    let mut needed = 0;
    // SAFETY: this is the documented size query, with no output buffer.
    unsafe { GetTokenInformation(token, TokenUser, null_mut(), 0, &mut needed) };
    if io::Error::last_os_error().raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32)
        || !(size_of::<TOKEN_USER>()..=65536).contains(&(needed as usize))
    {
        return Err(io::Error::last_os_error());
    }
    let mut data = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
    // SAFETY: data has TOKEN_USER alignment and at least needed writable bytes.
    if unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            data.as_mut_ptr().cast(),
            needed,
            &mut needed,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(data)
}

pub(super) fn sid_string(sid: *mut c_void) -> io::Result<String> {
    let mut text = null_mut();
    // SAFETY: sid is an OS-provided SID; text receives a LocalAlloc allocation.
    if unsafe { ConvertSidToStringSidW(sid, &mut text) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let allocation = LocalAllocation(text.cast());
    let mut len = 0;
    // SAFETY: a SID string has a bounded, NUL-terminated Win32 allocation.
    while len < 256 && unsafe { *text.add(len) } != 0 {
        len += 1;
    }
    if len == 256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "invalid SID string",
        ));
    }
    // SAFETY: the bounded scan above found the terminator within this allocation.
    let result = String::from_utf16(unsafe { std::slice::from_raw_parts(text, len) })
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error));
    drop(allocation);
    result
}

struct LocalAllocation(*mut c_void);
impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // SAFETY: this allocation was returned by a LocalAlloc-based Windows API.
        unsafe { LocalFree(self.0) };
    }
}

/// Makes everything below `root` take its access from its parent again, as files Chromium
/// creates do. Its network sandbox reaches the profile only through inheritance: it grants
/// itself access on a folder, and files with a protected list of their own stay closed to it.
pub(crate) fn inherit_below(root: &Path) -> io::Result<()> {
    let mut acl = ACL::default();
    // SAFETY: acl is writable and exactly the size given; an ACL with no entries needs no more.
    if unsafe { InitializeAcl(&mut acl, size_of::<ACL>() as u32, ACL_REVISION) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let mut pending = vec![root.to_owned()];
    while let Some(directory) = pending.pop() {
        for entry in std::fs::read_dir(&directory)? {
            let path = entry?.path();
            let metadata = std::fs::symlink_metadata(&path)?;
            if crate::is_reparse(&metadata) {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "reparse point",
                ));
            }
            let name = wide(path.as_os_str())?;
            // SAFETY: name is a terminated path and acl a valid empty list; both outlive the call,
            // which leaves the owner alone and replaces only the entries set on this object.
            let status = unsafe {
                SetNamedSecurityInfoW(
                    name.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION | UNPROTECTED_DACL_SECURITY_INFORMATION,
                    null_mut(),
                    null_mut(),
                    &acl,
                    null(),
                )
            };
            if status != 0 {
                return Err(io::Error::from_raw_os_error(status as i32));
            }
            if metadata.is_dir() {
                pending.push(path);
            }
        }
    }
    Ok(())
}

pub(crate) fn check_private_handle(file: &std::fs::File) -> io::Result<()> {
    super::file_acl::check(file, super::file_acl::Policy::Private)
}

pub(crate) struct PrivateSecurity {
    allocation: LocalAllocation,
}
impl PrivateSecurity {
    pub(crate) fn new() -> io::Result<Self> {
        let sid = current_sid()?;
        let sddl = wide(OsStr::new(&format!("O:{sid}G:{sid}D:P(A;OICI;GA;;;{sid})")))?;
        let mut descriptor = null_mut();
        // SAFETY: the NUL-terminated SDDL is live; descriptor receives an owned allocation.
        if unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            allocation: LocalAllocation(descriptor),
        })
    }
    pub(crate) fn attributes(&self) -> SECURITY_ATTRIBUTES {
        SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: self.allocation.0,
            bInheritHandle: 0,
        }
    }
    pub(crate) fn protect_file(&self, file: &std::fs::File) -> io::Result<()> {
        let mut owner = null_mut();
        let mut existing = null_mut();
        // SAFETY: file is open with READ_CONTROL; output pointers receive OS allocations.
        let status = unsafe {
            GetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                &mut owner,
                null_mut(),
                null_mut(),
                null_mut(),
                &mut existing,
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let existing = LocalAllocation(existing);
        let owner = sid_string(owner)?;
        if owner != current_sid()? {
            if owner != super::owner::ADMINISTRATORS {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "directory belongs to another user",
                ));
            }
            super::owner::reclaim(file)?;
        }
        let mut present = 0;
        let mut defaulted = 0;
        let mut acl = null_mut();
        // SAFETY: self owns a valid security descriptor and all outputs are writable.
        if unsafe {
            GetSecurityDescriptorDacl(self.allocation.0, &mut present, &mut acl, &mut defaulted)
        } == 0
            || present == 0
            || acl.is_null()
        {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: the open file is held throughout; acl is part of our live descriptor.
        let status = unsafe {
            SetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                acl,
                null(),
            )
        };
        drop(existing);
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    }
}

pub(crate) fn private_directory(path: &Path) -> io::Result<()> {
    create_private_directory(path, false)
}

pub(crate) fn private_directory_new(path: &Path) -> io::Result<()> {
    create_private_directory(path, true)
}

fn create_private_directory(path: &Path, exclusive: bool) -> io::Result<()> {
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    if !path.is_absolute() || path.components().count() > 128 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "private directory must be absolute and at most 128 levels deep",
        ));
    }
    let name = super::private_path::directory_name(path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        && !parent.exists()
    {
        if exclusive {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        private_directory(parent)?;
    }
    let security = PrivateSecurity::new()?;
    let attributes = security.attributes();
    // SAFETY: name and the non-inheritable security attributes remain live for the call.
    if unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } == 0 {
        let error = io::Error::last_os_error();
        if exclusive || error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
    }
    let mut options = std::fs::OpenOptions::new();
    options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    let file = if exclusive {
        options
            .access_mode(0x0002_0000 | 0x80)
            .share_mode(3)
            .open(path)?
    } else {
        super::owner::open_to_protect(&mut options, path)?
    };
    let metadata = file.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "private directory is a reparse point or not a directory",
        ));
    }
    if exclusive {
        check_private_handle(&file)
    } else {
        security.protect_file(&file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exclusive_private_directory_never_reuses_existing_data() {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("new-private");
        private_directory_new(&path).unwrap();
        let sentinel = path.join("sentinel");
        std::fs::write(&sentinel, b"preserved").unwrap();
        assert_eq!(
            private_directory_new(&path).unwrap_err().kind(),
            io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(sentinel).unwrap(), b"preserved");
    }

    #[test]
    fn embedded_nul_is_rejected() {
        assert!(wide(OsStr::new("a\0b")).is_err());
        assert!(wide(OsStr::new(&"x".repeat(32768))).is_err());
    }
    #[test]
    fn current_process_identity_and_private_directory_are_real() {
        let sid = current_sid().unwrap();
        assert!(sid.starts_with("S-1-"));
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("private");
        private_directory(&path).unwrap();
        assert!(path.is_dir());
        private_directory(&path).unwrap();
        let file = temporary.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        assert!(private_directory(&file).is_err());
    }
}
