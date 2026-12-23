//! What the service requires of a folder outside the data folder before it starts Linux with an
//! account's disk from there: `<location>\<account id>\`.
//!
//! Such a folder may be on a drive whose root lets every signed-in user change files, and only the
//! daemon says where it is. The daemon is not trusted, so its own check of the folder counts for
//! nothing here; `cm-platform` has the same limits for the folder a person picks.

use std::io;

use crate::drive_path::{self, PathProblem};
use crate::install_acl_policy::{is_volume_guid_root, writes_installed_object};
use crate::startup_diagnostics::{StartupStage, stage};

/// The longest location that keeps every file of an account's folder within 260 characters.
const MAX_LOCATION_UNITS: usize = 150;

const ERROR_ACCESS_DENIED: i32 = 5;
const DRIVE_FIXED: u32 = 3;
const FILE_PERSISTENT_ACLS: u32 = 0x8;

const SYSTEM: &str = "S-1-5-18";
const ADMINISTRATORS: &str = "S-1-5-32-544";
const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

/// The words reach the event log, which every user of the computer may read: they name no path,
/// account or SID.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub(crate) enum Refusal {
    #[error("the path is not a plain folder path on a drive")]
    Path,
    #[error("the path is too long")]
    PathTooLong,
    #[error("the path has characters outside this computer's language for non-Unicode programs")]
    NotInCodePage,
    #[error("the drive letter stands for something other than a drive")]
    DriveAlias,
    #[error("the drive is not a local fixed disk")]
    NotFixedDrive,
    #[error("the drive's file system keeps no permissions")]
    NoPermissions,
    #[error("a link or another kind of file is in its place")]
    NotPlain,
    #[error("what opened is not what the path names")]
    Elsewhere,
    #[error("it belongs to another account")]
    ForeignOwner,
    #[error("it inherits permissions")]
    Inherits,
    #[error("other accounts can change it")]
    ChangeableByOthers,
    #[error("other accounts have access to it")]
    OpenToOthers,
    #[error("its permissions have an entry of an unknown kind")]
    UnsupportedPermissions,
    #[error("the file is empty")]
    Empty,
}

/// Turns a refusal into the error whose public code tells the daemon about it. Errors Windows
/// reports, such as an unplugged drive, are not refusals and keep the code of any storage failure.
pub(crate) fn judged<T>(result: Result<T, Refusal>) -> io::Result<T> {
    let stage = match result {
        Err(Refusal::NotInCodePage) => stage::STORAGE_CHARACTERS,
        _ => stage::LOCATION_REFUSED,
    };
    result
        .map_err(|refusal| io::Error::new(io::ErrorKind::PermissionDenied, refusal))
        .at(stage)
}

/// The owner and DACL of an open file or folder.
#[derive(Clone, Debug)]
pub(crate) struct Access {
    pub(crate) owner: String,
    /// The DACL takes nothing from the folder above.
    pub(crate) is_protected: bool,
    /// `None` when there is no DACL, which lets everyone in.
    pub(crate) entries: Option<Vec<Entry>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Entry {
    Allow {
        sid: String,
        mask: u32,
        /// Counts only for what is created inside later.
        is_inherit_only: bool,
    },
    Deny,
    /// Any other kind, such as an entry with a condition.
    Other,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Folder,
    File,
}

/// The location as `X:\folder\…`.
pub(crate) fn root(storage: &str) -> Result<String, Refusal> {
    drive_path::normalize(storage, MAX_LOCATION_UNITS).map_err(|problem| match problem {
        PathProblem::TooLong => Refusal::PathTooLong,
        PathProblem::NotLocal | PathProblem::Ambiguous => Refusal::Path,
    })
}

/// `target` is what Windows answered when asked what a drive letter stands for. Refused the same
/// for the system drive, this sign-in may read no letter at all, as when another program opened
/// Claude Manager with lowered rights: that has a public code of its own.
pub(crate) fn letter_target(
    target: io::Result<String>,
    ask_system_drive: impl FnOnce() -> io::Result<String>,
) -> io::Result<String> {
    let is_refused = |answer: &io::Result<String>| matches!(answer, Err(error) if error.raw_os_error() == Some(ERROR_ACCESS_DENIED));
    if is_refused(&target) && is_refused(&ask_system_drive()) {
        target.at(stage::DRIVES_HIDDEN)
    } else {
        target
    }
}

/// Judges what a drive letter stands for in this sign-in, before Windows is asked anything about
/// the drive: for a network folder that could reach its server. Every volume on a disk has a
/// numbered name; SUBST and other aliases start with `\??\` or go on into a folder.
pub(crate) fn drive_letter(target: &str) -> Result<(), Refusal> {
    match target.strip_prefix(r"\Device\HarddiskVolume") {
        Some(number)
            if !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit()) =>
        {
            Ok(())
        }
        None if !target.starts_with(r"\??\") => Err(Refusal::NotFixedDrive),
        _ => Err(Refusal::DriveAlias),
    }
}

/// Judges what `GetDriveTypeW` says of a drive.
pub(crate) fn fixed(kind: u32) -> Result<(), Refusal> {
    if kind == DRIVE_FIXED {
        Ok(())
    } else {
        Err(Refusal::NotFixedDrive)
    }
}

/// Judges the drive's root once open, by the volume behind the handle: the letter may have been
/// pointed elsewhere after [`drive_letter`].
pub(crate) fn volume(path: &str, kind: u32, flags: u32) -> Result<(), Refusal> {
    if !is_volume_guid_root(path) {
        return Err(Refusal::DriveAlias);
    }
    fixed(kind)?;
    if flags & FILE_PERSISTENT_ACLS == 0 {
        return Err(Refusal::NoPermissions);
    }
    Ok(())
}

/// Whether QEMU opens what was judged at `path`. It takes paths in the computer's ANSI code page,
/// where Windows swaps a character that page lacks for a similar one or `?`: `D:\Łukasz` can turn
/// into a `D:\Lukasz` that someone else made. `read` is `path` after that.
pub(crate) fn same_to_qemu(path: &str, read: &str) -> Result<(), Refusal> {
    if path == read {
        Ok(())
    } else {
        Err(Refusal::NotInCodePage)
    }
}

/// The path of `name` directly inside the folder at `parent`.
pub(crate) fn join(parent: &str, name: &str) -> String {
    format!("{}\\{name}", parent.strip_suffix('\\').unwrap_or(parent))
}

/// Whether what opened as `name` inside `parent` is there: both paths come from open handles, so
/// a link, a short name or a letter pointed elsewhere shows.
pub(crate) fn inside(parent: &str, name: &str, opened: &str) -> Result<(), Refusal> {
    let is_inside = opened
        .strip_prefix(&join(parent, ""))
        .is_some_and(|found| found == name || found.to_lowercase() == name.to_lowercase());
    if is_inside {
        Ok(())
    } else {
        Err(Refusal::Elsewhere)
    }
}

/// Judges a folder above the location, `is_drive` for the drive's root. Others may use it, but
/// must not be able to replace what is on the way to the disk. As for an installation folder, a
/// drive's root may let them create files: a root can't be renamed, and the location's own folder
/// keeps them out.
pub(crate) fn above(access: &Access, user: &str, is_drive: bool) -> Result<(), Refusal> {
    let trusted =
        |sid: &str| sid == user || matches!(sid, SYSTEM | ADMINISTRATORS | TRUSTED_INSTALLER);
    if !trusted(&access.owner) {
        return Err(Refusal::ForeignOwner);
    }
    let entries = access.entries.as_ref().ok_or(Refusal::ChangeableByOthers)?;
    for entry in entries {
        match entry {
            Entry::Allow {
                is_inherit_only: true,
                ..
            }
            | Entry::Deny => {}
            Entry::Allow { sid, mask, .. } => {
                if writes_installed_object(*mask, is_drive) && !trusted(sid) {
                    return Err(Refusal::ChangeableByOthers);
                }
            }
            Entry::Other => return Err(Refusal::UnsupportedPermissions),
        }
    }
    Ok(())
}

/// Judges the location's own folder, and with the account's SID as `guest` its folder and files:
/// nobody else may even read them. Entries for later files count too, since those inherit them.
/// Only a folder must be cut off from the one above it; its files take their entries from it.
pub(crate) fn private(
    access: &Access,
    user: &str,
    guest: Option<&str>,
    kind: Kind,
) -> Result<(), Refusal> {
    if access.owner != user {
        return Err(Refusal::ForeignOwner);
    }
    let entries = access.entries.as_ref().ok_or(Refusal::OpenToOthers)?;
    for entry in entries {
        match entry {
            Entry::Allow { sid, .. } => {
                if sid != user
                    && !matches!(sid.as_str(), SYSTEM | ADMINISTRATORS)
                    && Some(sid.as_str()) != guest
                {
                    return Err(Refusal::OpenToOthers);
                }
            }
            Entry::Deny => {}
            Entry::Other => return Err(Refusal::UnsupportedPermissions),
        }
    }
    if kind == Kind::Folder && !access.is_protected {
        return Err(Refusal::Inherits);
    }
    Ok(())
}

/// Judges the account's folder or a file of it after the service gave `guest` its access: still
/// private, and the account holds exactly `mask`, on nothing created later.
pub(crate) fn granted(
    access: &Access,
    user: &str,
    guest: &str,
    mask: u32,
    kind: Kind,
) -> Result<(), Refusal> {
    private(access, user, Some(guest), kind)?;
    let mut entries = access
        .entries
        .iter()
        .flatten()
        .filter_map(|entry| match entry {
            Entry::Allow {
                sid,
                mask,
                is_inherit_only,
            } if sid == guest => Some((*mask, *is_inherit_only)),
            _ => None,
        });
    if entries.next() == Some((mask, false)) && entries.next().is_none() {
        Ok(())
    } else {
        Err(Refusal::OpenToOthers)
    }
}

#[cfg(test)]
#[path = "linux_location_policy_tests.rs"]
mod tests;
