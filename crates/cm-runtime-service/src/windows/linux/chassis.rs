#![allow(unsafe_code)]

use std::fs::File;
use std::io::{self, Read, Write};
use std::marker::PhantomData;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::ERROR_NO_TOKEN;
use windows_sys::Win32::Security::{ImpersonateLoggedOnUser, TOKEN_IMPERSONATE, TOKEN_QUERY};
use windows_sys::Win32::System::Threading::{GetCurrentThread, OpenThreadToken, SetThreadToken};

use crate::startup_diagnostics::without_text;
use crate::windows::{Peer, container::Container, files, permissions};

/// A private table file in the account's VM folder, removed again as the account's own user.
///
/// The folder grants only that user and the guest, so the service (LocalSystem) could not
/// remove it after QEMU is reaped.
pub(super) struct Chassis {
    pin: Option<File>,
    file: PathBuf,
    owner: OwnedHandle,
    pub(super) path: PathBuf,
}

impl Chassis {
    pub(super) fn prepare(
        directory: &Path,
        peer: &Peer,
        container: &Container,
        bytes: &[u8],
    ) -> io::Result<Self> {
        let table = Self::create(directory, bytes, peer.token.try_clone()?)?;
        let pin = table.pin.as_ref().ok_or_else(invalid)?;
        if permissions::owner(pin)? != peer.sid {
            return Err(invalid());
        }
        let acl = permissions::writable_handle(&table.file, false)?;
        if cm_platform::file_identity(&acl)? != cm_platform::file_identity(pin)? {
            return Err(invalid());
        }
        let legacy = container.legacy_linux_sid()?;
        permissions::migrate_linux_guest(
            &acl,
            legacy.pointer(),
            container.package.pointer(),
            0x0012_0089,
            &peer.sid,
        )?;
        Ok(table)
    }

    fn create(directory: &Path, bytes: &[u8], owner: OwnedHandle) -> io::Result<Self> {
        if bytes.len() > 512 {
            return Err(invalid());
        }
        let mut temporary = tempfile::Builder::new()
            .prefix(".cm-smbios-")
            .suffix(".bin")
            .tempfile_in(directory)
            .map_err(without_text)?;
        temporary.write_all(bytes).map_err(without_text)?;
        temporary.as_file().sync_all()?;
        let identity = cm_platform::file_identity(temporary.as_file())?;
        let temporary = temporary.into_temp_path();
        let pin = files::open(&temporary, false)?;
        let mut found = Vec::new();
        (&pin).take(513).read_to_end(&mut found)?;
        if cm_platform::file_identity(&pin)? != identity || found != bytes {
            return Err(invalid());
        }
        let path = crate::launch_path::volume_path(&files::volume_guid_path(&pin)?)?;
        // From here on the file is removed by `Drop`, as `owner`.
        let file = temporary.keep().map_err(|error| error.error)?;
        Ok(Self {
            pin: Some(pin),
            file,
            owner,
            path,
        })
    }
}

impl Drop for Chassis {
    fn drop(&mut self) {
        drop(self.pin.take());
        if let Err(error) = remove_as(&self.owner, &self.file) {
            crate::windows::diagnostics::cleanup_failure("SMBIOS table", &error);
        }
    }
}

fn remove_as(owner: &OwnedHandle, file: &Path) -> io::Result<()> {
    let _owner = AsOwner::enter(owner)?;
    match std::fs::remove_file(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Impersonates `owner` on this thread and restores whatever the thread used before, so a
/// table dropped inside another impersonation does not end it early.
struct AsOwner {
    previous: Option<OwnedHandle>,
    _thread: PhantomData<*mut ()>,
}

impl AsOwner {
    fn enter(owner: &OwnedHandle) -> io::Result<Self> {
        let mut previous = null_mut();
        // SAFETY: the current thread token is queried without changing it.
        let opened = unsafe {
            OpenThreadToken(
                GetCurrentThread(),
                TOKEN_QUERY | TOKEN_IMPERSONATE,
                1,
                &mut previous,
            )
        };
        let previous = if opened != 0 {
            // SAFETY: successful OpenThreadToken transferred this handle.
            Some(unsafe { OwnedHandle::from_raw_handle(previous) })
        } else if io::Error::last_os_error().raw_os_error() == Some(ERROR_NO_TOKEN as i32) {
            None
        } else {
            return Err(io::Error::last_os_error());
        };
        let guard = Self {
            previous,
            _thread: PhantomData,
        };
        // SAFETY: owner is the requesting user's live token; the guard restores this thread.
        if unsafe { ImpersonateLoggedOnUser(owner.as_raw_handle()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(guard)
    }
}

impl Drop for AsOwner {
    fn drop(&mut self) {
        let previous = self
            .previous
            .as_ref()
            .map_or(null_mut(), AsRawHandle::as_raw_handle);
        // SAFETY: the guard is thread-bound and restores exactly its saved token.
        if unsafe { SetThreadToken(null(), previous) } == 0 {
            std::process::abort();
        }
    }
}

fn invalid() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "invalid private SMBIOS table",
    )
}

#[cfg(test)]
mod tests {
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt;

    use windows_sys::Win32::Security::TOKEN_DUPLICATE;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    use super::*;

    fn own_token() -> OwnedHandle {
        let mut token = null_mut();
        // SAFETY: this opens the test process's own token for impersonation.
        let opened = unsafe {
            OpenProcessToken(
                GetCurrentProcess(),
                TOKEN_QUERY | TOKEN_DUPLICATE | TOKEN_IMPERSONATE,
                &mut token,
            )
        };
        assert_ne!(opened, 0, "{}", io::Error::last_os_error());
        // SAFETY: successful OpenProcessToken transferred this handle.
        unsafe { OwnedHandle::from_raw_handle(token) }
    }

    fn impersonating() -> bool {
        let mut token = null_mut();
        // SAFETY: only queries the current thread token.
        let opened = unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 1, &mut token) };
        if opened != 0 {
            // SAFETY: successful OpenThreadToken transferred this handle.
            drop(unsafe { OwnedHandle::from_raw_handle(token) });
        }
        opened != 0
    }

    fn table() -> Vec<u8> {
        let profile = cm_model::HardwareProfile::generate_new(
            cm_model::HardwareArch::X86_64,
            [41; 32],
            &[],
            4096,
        )
        .unwrap();
        let fields = vec![format!(
            "type=3,manufacturer={},version={},serial={},asset={}",
            profile.chassis.manufacturer,
            profile.chassis.version,
            profile.chassis.serial,
            profile.chassis.asset_tag
        )];
        profile
            .presentation
            .unwrap()
            .chassis_table(&fields)
            .unwrap()
            .unwrap()
    }

    #[test]
    fn the_private_table_is_pinned_against_changes_and_removed_after_release() {
        let directory = tempfile::tempdir().unwrap();
        let bytes = table();
        let table = Chassis::create(directory.path(), &bytes, own_token()).unwrap();
        let file = table.file.clone();
        assert_eq!(std::fs::read(&file).unwrap(), bytes);
        assert!(OpenOptions::new().write(true).open(&file).is_err());
        assert!(std::fs::rename(&file, directory.path().join("replaced.bin")).is_err());
        assert!(table.path.to_str().unwrap().starts_with(r"\\?\Volume{"));
        drop(table);
        assert!(!file.exists());
        assert!(!impersonating());
        assert!(
            std::fs::read_dir(directory.path())
                .unwrap()
                .next()
                .is_none()
        );
    }

    #[test]
    fn a_table_released_inside_an_impersonation_keeps_that_impersonation() {
        let directory = tempfile::tempdir().unwrap();
        let bytes = table();
        let token = own_token();
        let outer = AsOwner::enter(&token).unwrap();
        let table = Chassis::create(directory.path(), &bytes, own_token()).unwrap();
        let file = table.file.clone();
        drop(table);
        assert!(!file.exists());
        assert!(impersonating());
        drop(outer);
        assert!(!impersonating());
    }

    #[test]
    fn a_failed_removal_is_reported_and_leaves_the_thread_unchanged() {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join(".cm-smbios-held.bin");
        std::fs::write(&file, b"table").unwrap();
        // Another handle that refuses delete sharing makes the removal fail.
        let held = OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&file)
            .unwrap();
        assert!(remove_as(&own_token(), &file).is_err());
        assert!(!impersonating());
        drop(held);
        remove_as(&own_token(), &file).unwrap();
        assert!(!file.exists());
        remove_as(&own_token(), &file).unwrap();
    }

    #[test]
    fn a_table_that_cannot_be_written_names_no_path() {
        let directory = tempfile::tempdir().unwrap();
        let missing = directory.path().join("missing-account");
        let error = Chassis::create(&missing, &table(), own_token())
            .err()
            .unwrap();
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(!error.to_string().contains("missing-account"), "{error}");
    }

    #[test]
    fn unbounded_tables_are_refused_before_creating_a_file() {
        let directory = tempfile::tempdir().unwrap();
        assert!(Chassis::create(directory.path(), &[0; 513], own_token()).is_err());
        assert!(
            std::fs::read_dir(directory.path())
                .unwrap()
                .next()
                .is_none()
        );
    }
}
