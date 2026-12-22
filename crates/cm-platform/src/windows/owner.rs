//! Who files belong to. An elevated process, which is everything the built-in Administrator
//! account runs and anything started with "Run as administrator", gives what it creates to the
//! Administrators group instead of the person, and private files must be the person's own.

#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io;
use std::mem::size_of;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Security::Authorization::{SE_FILE_OBJECT, SetSecurityInfo};
use windows_sys::Win32::Security::{
    OWNER_SECURITY_INFORMATION, SetTokenInformation, TOKEN_ADJUST_DEFAULT, TOKEN_OWNER,
    TOKEN_QUERY, TOKEN_USER, TokenOwner,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::security::{owned, token_user};

/// READ_CONTROL, WRITE_DAC and FILE_READ_ATTRIBUTES: what protecting a file takes.
const PROTECT_ACCESS: u32 = 0x0002_0000 | 0x0004_0000 | 0x80;
const WRITE_OWNER: u32 = 0x0008_0000;

fn process_user(access: u32) -> io::Result<(std::os::windows::io::OwnedHandle, Vec<usize>)> {
    let mut token = null_mut();
    // SAFETY: the pseudo handle names this process; token receives one new handle.
    if unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    let token = owned(token)?;
    let user = token_user(token.as_raw_handle())?;
    Ok((token, user))
}

/// Makes the person the owner of everything this process, and every program it starts from
/// now on, creates. Call it first thing, before anything creates a file.
pub fn own_new_files() -> io::Result<()> {
    let (token, user) = process_user(TOKEN_QUERY | TOKEN_ADJUST_DEFAULT)?;
    let owner = TOKEN_OWNER {
        // SAFETY: token_user's buffer holds an initialized TOKEN_USER and the SID it points to.
        Owner: unsafe { &*user.as_ptr().cast::<TOKEN_USER>() }.User.Sid,
    };
    // SAFETY: the token is open for TOKEN_ADJUST_DEFAULT, and owner and its SID outlive the call.
    if unsafe {
        SetTokenInformation(
            token.as_raw_handle(),
            TokenOwner,
            (&raw const owner).cast(),
            size_of::<TOKEN_OWNER>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

/// Gives a file the Administrators group owns back to the person. Only an administrator can
/// make such a file, and an administrator could change the person's files anyway.
pub(crate) fn reclaim(file: &File) -> io::Result<()> {
    let (_token, user) = process_user(TOKEN_QUERY)?;
    // SAFETY: token_user's buffer holds an initialized TOKEN_USER and the SID it points to.
    let sid = unsafe { &*user.as_ptr().cast::<TOKEN_USER>() }.User.Sid;
    // SAFETY: the handle is live, the SID outlives the call, and nothing else is changed.
    let status = unsafe {
        SetSecurityInfo(
            file.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            sid,
            null_mut(),
            null(),
            null(),
        )
    };
    if status != 0 {
        return Err(io::Error::from_raw_os_error(status as i32));
    }
    Ok(())
}

/// Opens `path` for `PrivateSecurity::protect_file`, also able to take it back from the
/// Administrators group where its access list allows that.
pub(crate) fn open_to_protect(options: &mut OpenOptions, path: &Path) -> io::Result<File> {
    match options.access_mode(PROTECT_ACCESS | WRITE_OWNER).open(path) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            options.access_mode(PROTECT_ACCESS).open(path)
        }
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::private_access::ADMINISTRATORS;
    use crate::windows::security::{current_sid, sid_string};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Authorization::{ConvertStringSidToSidW, GetSecurityInfo};

    fn owner_of(path: &Path) -> String {
        let file = OpenOptions::new()
            .access_mode(0x0002_0000)
            .custom_flags(0x0200_0000)
            .open(path)
            .expect("open for READ_CONTROL");
        let mut owner = null_mut();
        let mut descriptor = null_mut();
        // SAFETY: the live handle and writable outputs follow GetSecurityInfo's contract.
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
        assert_eq!(status, 0);
        let sid = sid_string(owner).expect("owner SID");
        // SAFETY: GetSecurityInfo returns a LocalAlloc allocation.
        unsafe { LocalFree(descriptor) };
        sid
    }

    /// Hands the file to the Administrators group, as an elevated process's files are; false
    /// when this process may not (it is not elevated).
    fn give_to_administrators(path: &Path) -> bool {
        let file = OpenOptions::new()
            .access_mode(WRITE_OWNER)
            .custom_flags(0x0200_0000)
            .open(path)
            .expect("open for WRITE_OWNER");
        let text: Vec<u16> = ADMINISTRATORS.encode_utf16().chain([0]).collect();
        let mut sid = null_mut();
        // SAFETY: the terminated SID text is live; sid receives a LocalAlloc allocation.
        assert_ne!(
            unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut sid) },
            0
        );
        // SAFETY: the handle is live and the SID outlives the call.
        let status = unsafe {
            SetSecurityInfo(
                file.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                sid,
                null_mut(),
                null(),
                null(),
            )
        };
        // SAFETY: ConvertStringSidToSidW allocates with LocalAlloc.
        unsafe { LocalFree(sid) };
        status == 0
    }

    #[test]
    fn new_files_belong_to_the_person() {
        own_new_files().expect("default owner");
        let directory = tempfile::tempdir().expect("temporary directory");
        let path = directory.path().join("file");
        std::fs::write(&path, b"x").expect("file");
        std::fs::create_dir(directory.path().join("folder")).expect("folder");
        let me = current_sid().expect("user SID");
        assert_eq!(owner_of(&path), me);
        assert_eq!(owner_of(&directory.path().join("folder")), me);
    }

    #[test]
    fn folders_and_files_an_elevated_run_left_are_taken_back() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let folder = directory.path().join("data");
        std::fs::create_dir(&folder).expect("folder");
        let file = folder.join("state");
        std::fs::write(&file, b"x").expect("file");
        if !give_to_administrators(&folder) || !give_to_administrators(&file) {
            println!("SKIP: not elevated, so nothing here can belong to the Administrators group");
            return;
        }
        assert_eq!(owner_of(&folder), ADMINISTRATORS);
        crate::create_private_dir(&folder).expect("private folder taken back");
        let opened = File::open(&file).expect("file");
        crate::protect_private_file(&file, &opened).expect("private file taken back");
        let me = current_sid().expect("user SID");
        assert_eq!(owner_of(&folder), me);
        assert_eq!(owner_of(&file), me);
        crate::check_private_directory(&folder).expect("private folder passes the check");
        crate::check_private_file(&opened).expect("private file passes the check");
    }

    #[test]
    fn a_folder_that_only_has_to_be_there_is_not_taken_back() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let folder = directory.path().join("library");
        std::fs::create_dir(&folder).expect("folder");
        if !give_to_administrators(&folder) {
            println!("SKIP: not elevated, so nothing here can belong to the Administrators group");
            return;
        }
        crate::create_private_dir_if_missing(&folder).expect("folder accepted");
        assert_eq!(owner_of(&folder), ADMINISTRATORS);
    }
}
