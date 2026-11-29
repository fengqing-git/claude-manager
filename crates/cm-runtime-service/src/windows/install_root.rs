#![allow(unsafe_code)]

use super::{files, install_path, ownership};
use crate::install_refusal::{self, Reason, Refusal};
use std::io;
use std::path::Path;
use std::ptr::null_mut;
use windows_sys::Win32::Security::{
    CheckTokenMembership, CreateWellKnownSid, WinBuiltinAdministratorsSid,
};

/// Creates or checks the folder of a new installation. A refusal says why as a
/// [`Refusal`](crate::install_refusal::Refusal), which the helper's exit code carries.
pub fn prepare_install(root: &Path) -> io::Result<()> {
    require_administrator().map_err(|error| Refusal::error(Reason::NotAdministrator, 0, error))?;
    let root = install_path::checked(root)?;
    let _held = install_path::pin(&root, true)?;
    if std::fs::read_dir(&root)
        .and_then(|mut entries| entries.next().transpose())
        .map_err(|error| install_refusal::at(0, error))?
        .is_some()
    {
        ownership::adopt_tree(&root).map_err(|error| install_refusal::at(0, error))?;
        files::InstalledRelease::load_scoped(&root, false).map_err(|error| {
            Refusal::error(
                Reason::NotEmpty,
                0,
                io::Error::new(
                    error.kind(),
                    format!(
                        "the nonempty installation folder is not a verified Claude Manager release; its contents were preserved: {error}"
                    ),
                ),
            )
        })?;
    }
    Ok(())
}

/// An installation an interrupted update left with programs that differ from its signed
/// inventory, which a reinstall may replace: the folder checks of [`prepare_install`] still
/// apply, the inventory must still be validly signed, and the programs must still be owned and
/// protected as installed ones.
pub fn prepare_repair(root: &Path) -> io::Result<()> {
    ownership::seal_install(root)?;
    files::InstalledRelease::load_for_repair(root)
}

/// Removes the runtime service of such an installation, whose own service program may refuse to
/// do it because it no longer matches the inventory.
pub fn uninstall_for_repair(root: &Path) -> io::Result<()> {
    prepare_repair(root)?;
    super::service_control::remove_service()
}

pub fn verify_installed_control(root: &Path) -> io::Result<()> {
    ownership::seal_install(root)?;
    let root = install_path::checked(root)?;
    files::InstalledRelease::load_scoped(&root, false).map(|_| ())
}

pub(super) fn require_administrator() -> io::Result<()> {
    let mut sid = [0usize; 9];
    let mut size = std::mem::size_of_val(&sid) as u32;
    // SAFETY: aligned storage exceeds SECURITY_MAX_SID_SIZE and the domain SID is unused.
    if unsafe {
        CreateWellKnownSid(
            WinBuiltinAdministratorsSid,
            null_mut(),
            sid.as_mut_ptr().cast(),
            &mut size,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    let mut member = 0;
    // SAFETY: the constructed SID is valid; null token checks the effective current token.
    if unsafe { CheckTokenMembership(null_mut(), sid.as_ptr().cast_mut().cast(), &mut member) } == 0
    {
        return Err(io::Error::last_os_error());
    }
    if member == 0 {
        return Err(denied());
    }
    Ok(())
}

fn denied() -> io::Error {
    io::Error::new(
        io::ErrorKind::PermissionDenied,
        "administrator installation context is required",
    )
}
