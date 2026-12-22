#![allow(unsafe_code)]

use std::ffi::{OsStr, c_void};
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::size_of;
use std::os::windows::ffi::OsStrExt;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    ERROR_INSUFFICIENT_BUFFER, ERROR_PATH_NOT_FOUND, HANDLE, LocalFree,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, GetSecurityInfo,
    SE_FILE_OBJECT, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    DACL_SECURITY_INFORMATION, GetKernelObjectSecurity, GetSecurityDescriptorDacl,
    GetTokenInformation, OWNER_SECURITY_INFORMATION, PROTECTED_DACL_SECURITY_INFORMATION,
    SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateDirectoryW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_LIST_DIRECTORY, FILE_READ_ATTRIBUTES, READ_CONTROL,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use crate::private_access::{Folder, Protection, accept, is_to_take_back, make_private};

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

pub(crate) fn sid_string(sid: *mut c_void) -> io::Result<String> {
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

pub(crate) fn check_private_handle(file: &File) -> io::Result<()> {
    super::file_acl::check(file, super::file_acl::Policy::Private)
}

pub(crate) struct PrivateSecurity {
    allocation: LocalAllocation,
}
impl PrivateSecurity {
    pub(crate) fn new() -> io::Result<Self> {
        let sid = current_sid()?;
        // FA, not GA, which Windows would store as two entries.
        Self::from_sddl(&format!("O:{sid}G:{sid}D:P(A;OICI;FA;;;{sid})"))
    }
    fn from_sddl(sddl: &str) -> io::Result<Self> {
        let sddl = wide(OsStr::new(sddl))?;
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
    pub(crate) fn protect_file(&self, file: &File) -> io::Result<()> {
        if is_to_take_back(&owner_of(file)?, &current_sid()?)? {
            super::owner::reclaim(file)?;
        }
        self.set_access(file)
    }
    /// Sets who can use `file`, and for a folder also who can use everything in it.
    fn set_access(&self, file: &File) -> io::Result<()> {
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
        if status == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(status as i32))
        }
    }
}

/// The SID of whoever `file`, open with READ_CONTROL, belongs to.
fn owner_of(file: &File) -> io::Result<String> {
    let mut owner = null_mut();
    let mut descriptor = null_mut();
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
            &mut descriptor,
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    let _descriptor = LocalAllocation(descriptor);
    sid_string(owner)
}

impl Folder for File {
    fn owner(&self) -> io::Result<String> {
        owner_of(self)
    }

    fn protection(&self) -> Option<Protection> {
        // Far more than a private folder's takes. One that does not fit is not private.
        let mut descriptor = [0_u32; 256];
        let mut length = 0;
        // SAFETY: descriptor is aligned for a security descriptor, and the call is told how many
        // bytes it can write there; self is open with READ_CONTROL.
        if unsafe {
            GetKernelObjectSecurity(
                self.as_raw_handle(),
                OWNER_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                descriptor.as_mut_ptr().cast(),
                size_of_val(&descriptor) as u32,
                &mut length,
            )
        } == 0
        {
            return None;
        }
        let bytes: Vec<u8> = descriptor
            .iter()
            .flat_map(|word| word.to_ne_bytes())
            .collect();
        Protection::read(bytes.get(..length as usize)?)
    }

    fn take_back(&self) -> io::Result<()> {
        super::owner::reclaim(self)
    }

    fn protect(&self) -> io::Result<()> {
        PrivateSecurity::new()?.set_access(self)
    }
}

/// What is done about a folder that is there already.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Existing {
    /// It is made private.
    Tighten,
    /// It is checked and stays as it is.
    Accept,
    /// It is an error.
    Refuse,
}

pub(crate) fn private_directory(path: &Path) -> io::Result<()> {
    create_private_directory(path, Existing::Tighten)
}

pub(crate) fn private_directory_new(path: &Path) -> io::Result<()> {
    create_private_directory(path, Existing::Refuse)
}

pub(crate) fn private_directory_if_missing(path: &Path) -> io::Result<()> {
    check_path(path)?;
    match accept_directory(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            create_private_directory(path, Existing::Accept)
        }
        result => result,
    }
}

fn check_path(path: &Path) -> io::Result<()> {
    if !path.is_absolute() || path.components().count() > 128 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "private directory must be absolute and at most 128 levels deep",
        ));
    }
    Ok(())
}

fn check_is_folder(file: &File) -> io::Result<()> {
    let metadata = file.metadata()?;
    if !metadata.is_dir() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "private directory is a reparse point or not a directory",
        ));
    }
    Ok(())
}

/// Checks a folder that is there already, opened without the rights to change whose it is or who
/// can use it.
fn accept_directory(path: &Path) -> io::Result<()> {
    let folder = OpenOptions::new()
        .access_mode(READ_CONTROL | FILE_READ_ATTRIBUTES | FILE_LIST_DIRECTORY)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    check_is_folder(&folder)?;
    accept(&folder, &current_sid()?)
}

fn create_private_directory(path: &Path, existing: Existing) -> io::Result<()> {
    check_path(path)?;
    let name = super::private_path::directory_name(path)?;
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        && !parent.exists()
    {
        match existing {
            Existing::Tighten => private_directory(parent)?,
            Existing::Accept => private_directory_if_missing(parent)?,
            Existing::Refuse => {
                return Err(io::Error::from_raw_os_error(ERROR_PATH_NOT_FOUND as i32));
            }
        }
    }
    let security = PrivateSecurity::new()?;
    let attributes = security.attributes();
    // SAFETY: name and the non-inheritable security attributes remain live for the call.
    let is_new = unsafe { CreateDirectoryW(name.as_ptr(), &attributes) } != 0;
    if !is_new {
        let error = io::Error::last_os_error();
        if existing == Existing::Refuse || error.kind() != io::ErrorKind::AlreadyExists {
            return Err(error);
        }
        if existing == Existing::Accept {
            return accept_directory(path);
        }
    }
    let mut options = OpenOptions::new();
    options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT);
    let file = if existing == Existing::Refuse {
        options
            .access_mode(0x0002_0000 | 0x80)
            .share_mode(3)
            .open(path)?
    } else {
        super::owner::open_to_protect(&mut options, path)?
    };
    check_is_folder(&file)?;
    if existing == Existing::Refuse {
        check_private_handle(&file)
    } else if is_new {
        security.protect_file(&file)
    } else {
        make_private(&file, &current_sid()?)
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::private_access::Entry;

    fn opened(path: &Path) -> File {
        let mut options = OpenOptions::new();
        options.custom_flags(FILE_FLAG_BACKUP_SEMANTICS);
        crate::windows::owner::open_to_protect(&mut options, path).unwrap()
    }

    fn set_access(path: &Path, list: &str) {
        let security = PrivateSecurity::from_sddl(list).unwrap();
        security.set_access(&opened(path)).unwrap();
    }

    /// What a folder only this person can use reads back as.
    fn private() -> Protection {
        let me = current_sid().unwrap();
        Protection {
            owner: me.clone(),
            is_protected: true,
            entries: vec![Entry {
                kind: 0,
                flags: 0x03,
                rights: 0x001f_01ff,
                sid: me,
            }],
        }
    }

    fn everybody_reads(path: &Path) -> bool {
        let found = opened(path).protection().expect("security descriptor");
        found.entries.iter().any(|entry| entry.sid == "S-1-1-0")
    }

    /// Moves a file into `folder` that everybody can read, as all made where it comes from. It
    /// stays so until Windows passes the folder's own list on, and that takes setting the list.
    fn move_open_file_into(folder: &Path) -> PathBuf {
        let made_in = tempfile::tempdir_in(folder.parent().unwrap()).unwrap();
        let me = current_sid().unwrap();
        set_access(
            made_in.path(),
            &format!("D:P(A;OICI;FA;;;{me})(A;OICI;FR;;;WD)"),
        );
        let old = made_in.path().join("open");
        std::fs::write(&old, b"x").unwrap();
        let new = folder.join("open");
        std::fs::rename(&old, &new).unwrap();
        assert!(everybody_reads(&new));
        new
    }

    #[test]
    fn a_new_folder_reads_back_as_private() {
        crate::own_new_files().expect("default owner");
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("made");
        private_directory(&path).unwrap();
        assert_eq!(opened(&path).protection(), Some(private()));
        let path = temporary.path().join("made-new");
        private_directory_new(&path).unwrap();
        assert_eq!(opened(&path).protection(), Some(private()));
    }

    #[test]
    fn a_folder_that_is_private_already_is_not_written_again() {
        crate::own_new_files().expect("default owner");
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("private");
        private_directory(&path).unwrap();
        let inside = move_open_file_into(&path);
        private_directory(&path).unwrap();
        assert!(everybody_reads(&inside), "the folder was written again");
        // Without this the line above proves nothing: writing the same list does show.
        opened(&path).protect().unwrap();
        assert!(!everybody_reads(&inside), "the list was not passed on");
    }

    #[test]
    fn a_private_folder_of_an_earlier_version_is_not_written_again() {
        crate::own_new_files().expect("default owner");
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("private");
        private_directory(&path).unwrap();
        let me = current_sid().unwrap();
        set_access(&path, &format!("D:P(A;OICI;GA;;;{me})"));
        let inside = move_open_file_into(&path);
        let before = opened(&path).protection().expect("security descriptor");
        println!("stored as {before:x?}");
        private_directory(&path).unwrap();
        assert_eq!(opened(&path).protection(), Some(before));
        assert!(everybody_reads(&inside), "the folder was written again");
    }

    #[test]
    fn a_folder_that_is_not_private_is_made_so() {
        crate::own_new_files().expect("default owner");
        let me = current_sid().unwrap();
        for list in [None, Some(format!("D:P(A;OICI;FA;;;{me})(A;OICI;FR;;;WD)"))] {
            let temporary = tempfile::tempdir().unwrap();
            let path = temporary.path().join("folder");
            std::fs::create_dir(&path).unwrap();
            if let Some(list) = &list {
                set_access(&path, list);
            }
            private_directory(&path).unwrap();
            assert_eq!(opened(&path).protection(), Some(private()), "{list:?}");
        }
    }

    #[test]
    fn a_folder_that_only_has_to_be_there_stays_as_it_is() {
        crate::own_new_files().expect("default owner");
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("library");
        std::fs::create_dir(&path).unwrap();
        let inside = move_open_file_into(&path);
        let before = opened(&path).protection().expect("security descriptor");
        assert_ne!(before, private());
        private_directory_if_missing(&path).unwrap();
        // As when somebody makes it after it was looked for.
        create_private_directory(&path, Existing::Accept).unwrap();
        assert_eq!(opened(&path).protection(), Some(before));
        assert!(everybody_reads(&inside), "the folder was written");
    }

    #[test]
    fn a_folder_that_has_to_be_there_is_made_private_with_its_parents() {
        crate::own_new_files().expect("default owner");
        let temporary = tempfile::tempdir().unwrap();
        let parent = temporary.path().join("parent");
        let path = parent.join("library");
        private_directory_if_missing(&path).unwrap();
        for made in [&parent, &path] {
            assert_eq!(opened(made).protection(), Some(private()));
        }
    }

    #[test]
    fn files_and_links_are_not_taken_for_folders() {
        let temporary = tempfile::tempdir().unwrap();
        let file = temporary.path().join("file");
        std::fs::write(&file, b"x").unwrap();
        let folder = temporary.path().join("folder");
        std::fs::create_dir(&folder).unwrap();
        let link = temporary.path().join("link");
        let mut refused = vec![file];
        match std::os::windows::fs::symlink_dir(&folder, &link) {
            Ok(()) => refused.push(link),
            Err(error) => println!("SKIP: no link to try, this account may not make one: {error}"),
        }
        for path in refused {
            for result in [
                private_directory(&path),
                private_directory_if_missing(&path),
            ] {
                assert_eq!(
                    result.unwrap_err().kind(),
                    io::ErrorKind::PermissionDenied,
                    "{}",
                    path.display()
                );
            }
        }
    }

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
