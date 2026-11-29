#![allow(unsafe_code)]

//! Gives what the installing administrator's own account owns in an installation back to the
//! Administrators group. Windows names a file's creator as its owner when the policy "Default
//! owner for objects created by members of the Administrators group" says "Object creator" (as on
//! some machines that sign in as the built-in Administrator), and every installed path must be
//! owned by SYSTEM, Administrators or TrustedInstaller. That account is an administrator, so the
//! change grants nothing new; anything owned by someone else is left for the checks to refuse.

use std::ffi::c_void;
use std::fs;
use std::io;
use std::os::windows::fs::MetadataExt;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::Path;
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    GetSecurityInfo, SE_FILE_OBJECT, SetSecurityInfo,
};
use windows_sys::Win32::Security::{
    CreateWellKnownSid, OWNER_SECURITY_INFORMATION, TOKEN_QUERY, TOKEN_USER, TokenUser,
    WinBuiltinAdministratorsSid,
};
use windows_sys::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ, FILE_SHARE_WRITE,
    OPEN_EXISTING, READ_CONTROL, WRITE_OWNER,
};
use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

use super::{files, identity, install_path, install_root};

/// More entries than any release holds; a folder past this is not walked further.
const MAX_ENTRIES: usize = 200_000;
const MAX_DEPTH: usize = 32;

/// Hands the installation at `root`, below its pinned and trusted ancestors, to the
/// Administrators group wherever the current account owns it. Returns how many paths changed.
pub fn seal_install(root: &Path) -> io::Result<usize> {
    install_root::require_administrator()?;
    let root = install_path::checked(root)?;
    let _held = install_path::pin(&root, false)?;
    adopt_tree(&root)
}

/// The walk behind [`seal_install`], for callers that already checked and pinned `root`.
pub(super) fn adopt_tree(root: &Path) -> io::Result<usize> {
    let owner = Owners::current()?;
    let mut walk = Walk {
        owner: &owner,
        seen: 0,
        changed: 0,
    };
    walk.visit(root, 0)?;
    Ok(walk.changed)
}

/// The SID of the account running this program.
pub(super) fn current_user() -> io::Result<String> {
    Ok(Owners::current()?.user)
}

/// Hands `path` alone to Administrators when the current account owns it; whether it did.
pub(super) fn adopt_one(path: &Path) -> io::Result<bool> {
    Owners::current()?.adopt(path)
}

struct Walk<'a> {
    owner: &'a Owners,
    seen: usize,
    changed: usize,
}

impl Walk<'_> {
    fn visit(&mut self, path: &Path, depth: usize) -> io::Result<()> {
        self.seen += 1;
        if self.seen > MAX_ENTRIES || depth > MAX_DEPTH {
            return Err(io::Error::other(
                "the installation folder holds more than a release can",
            ));
        }
        let metadata = fs::symlink_metadata(path)?;
        if self.owner.adopt(path)? {
            self.changed += 1;
        }
        // Links are handed over as links and never followed.
        if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 || !metadata.is_dir() {
            return Ok(());
        }
        for entry in fs::read_dir(path)? {
            self.visit(&entry?.path(), depth + 1)?;
        }
        Ok(())
    }
}

/// The account running this program and the Administrators group, as SIDs.
struct Owners {
    user: String,
    administrators: Vec<usize>,
}

impl Owners {
    fn current() -> io::Result<Self> {
        let mut token = null_mut();
        // SAFETY: the pseudo handle of this process is always valid; the token handle is owned below.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: OpenProcessToken returned a new handle this program now owns.
        let token = unsafe { OwnedHandle::from_raw_handle(token) };
        let information = identity::token_information(token.as_raw_handle(), TokenUser)?;
        // SAFETY: GetTokenInformation(TokenUser) wrote a TOKEN_USER at the start of the buffer.
        let user = unsafe { &*information.as_ptr().cast::<TOKEN_USER>() };
        let user = identity::sid_text(user.User.Sid)?;
        let mut administrators = vec![0usize; 9];
        let mut size = (administrators.len() * size_of::<usize>()) as u32;
        // SAFETY: aligned storage exceeds SECURITY_MAX_SID_SIZE and the domain SID is unused.
        if unsafe {
            CreateWellKnownSid(
                WinBuiltinAdministratorsSid,
                null_mut(),
                administrators.as_mut_ptr().cast(),
                &mut size,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            user,
            administrators,
        })
    }

    /// Makes Administrators the owner of `path` when this account owns it; whether it did.
    fn adopt(&self, path: &Path) -> io::Result<bool> {
        let name = files::wide(path.as_os_str())?;
        // SAFETY: the name is terminated; reparse points are opened as themselves.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                READ_CONTROL | WRITE_OWNER,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: CreateFileW returned a new handle this program now owns.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        if owner_of(&handle)? != self.user {
            return Ok(false);
        }
        // SAFETY: the handle has WRITE_OWNER and the SID is the well-known Administrators group,
        // which an administrator's token may name as owner.
        let status = unsafe {
            SetSecurityInfo(
                handle.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                self.administrators.as_ptr().cast_mut().cast(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        Ok(true)
    }
}

fn owner_of(handle: &OwnedHandle) -> io::Result<String> {
    let mut owner = null_mut();
    let mut descriptor: *mut c_void = null_mut();
    // SAFETY: the handle has READ_CONTROL and both outputs are writable.
    let status = unsafe {
        GetSecurityInfo(
            handle.as_raw_handle(),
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
    let text = identity::sid_text(owner);
    // SAFETY: GetSecurityInfo allocated this descriptor with LocalAlloc.
    unsafe { LocalFree(descriptor) };
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs an elevated administrator; elsewhere it says so and passes.
    #[test]
    fn hands_what_this_account_owns_to_administrators_and_leaves_the_rest() {
        if install_root::require_administrator().is_err() {
            eprintln!("skipped: not running as an administrator");
            return;
        }
        let owners = Owners::current().expect("owners");
        let folder = tempfile::tempdir().expect("folder");
        let nested = folder.path().join("browser");
        fs::create_dir(&nested).expect("nested");
        let mine = nested.join("runtime-release.json");
        let theirs = folder.path().join("system.txt");
        fs::write(&mine, b"{}").expect("mine");
        fs::write(&theirs, b"x").expect("theirs");
        set_owner_sid(&mine, &user_sid(&owners));
        set_owner_sid(&nested, &user_sid(&owners));
        set_owner_sid(&theirs, &owners.administrators);

        let changed = adopt_tree(folder.path()).expect("adopt");

        for path in [&mine, &nested, &theirs] {
            assert_eq!(owner_text(path), "S-1-5-32-544", "{}", path.display());
        }
        assert!(changed >= 2, "changed {changed}");
        assert_eq!(adopt_tree(folder.path()).expect("again"), 0);
    }

    fn user_sid(owners: &Owners) -> Vec<usize> {
        use windows_sys::Win32::Security::Authorization::ConvertStringSidToSidW;
        let text = files::wide(std::ffi::OsStr::new(&owners.user)).expect("wide");
        let mut sid = null_mut();
        // SAFETY: the text is a terminated SID string; the result is copied and freed below.
        assert_ne!(
            unsafe { ConvertStringSidToSidW(text.as_ptr(), &mut sid) },
            0
        );
        let mut copy = vec![0usize; 16];
        // SAFETY: SIDs are at most 68 bytes, which the copy holds.
        unsafe { std::ptr::copy_nonoverlapping(sid.cast::<u8>(), copy.as_mut_ptr().cast(), 68) };
        // SAFETY: ConvertStringSidToSidW allocated the SID with LocalAlloc.
        unsafe { LocalFree(sid) };
        copy
    }

    fn set_owner_sid(path: &Path, sid: &[usize]) {
        let name = files::wide(path.as_os_str()).expect("wide");
        // SAFETY: the name is terminated and the SID is valid for the call.
        let status = unsafe {
            windows_sys::Win32::Security::Authorization::SetNamedSecurityInfoW(
                name.as_ptr(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION,
                sid.as_ptr().cast_mut().cast(),
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        assert_eq!(status, 0, "set owner of {}", path.display());
    }

    fn owner_text(path: &Path) -> String {
        let name = files::wide(path.as_os_str()).expect("wide");
        // SAFETY: the name is terminated.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                READ_CONTROL,
                FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
                null_mut(),
                OPEN_EXISTING,
                FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT,
                null_mut(),
            )
        };
        assert_ne!(handle, INVALID_HANDLE_VALUE);
        // SAFETY: CreateFileW returned a new handle.
        let handle = unsafe { OwnedHandle::from_raw_handle(handle) };
        owner_of(&handle).expect("owner")
    }
}
