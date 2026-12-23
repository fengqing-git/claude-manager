//! What Windows must say of a drive and of the folders above a location, judged without a system
//! call so that it is tested everywhere. The account service holds every location to the same
//! rules each time it starts Linux (`cm-runtime-service`): what passes here has to pass there.

use std::io;
use std::path::PathBuf;

use super::DiskFolderRefusal;
use crate::private_access::ADMINISTRATORS;

const ERROR_ACCESS_DENIED: i32 = 5;

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;
const DRIVE_REMOTE: u32 = 4;
const DRIVE_CDROM: u32 = 5;
const DRIVE_RAMDISK: u32 = 6;

const FILE_PERSISTENT_ACLS: u32 = 0x8;
const FILE_SUPPORTS_SPARSE_FILES: u32 = 0x40;
const FILE_READ_ONLY_VOLUME: u32 = 0x8_0000;

/// Rights that let their holder change, replace or give away a folder above a location.
const FOLDER_WRITE_MASK: u32 = 0x500d_0156;
/// The same for a drive's root, where Windows lets every user make folders and neither rename
/// nor delete those of others.
const DRIVE_WRITE_MASK: u32 = 0x500c_0040;

const SYSTEM: &str = "S-1-5-18";
/// Owns the system drive's root.
const TRUSTED_INSTALLER: &str = "S-1-5-80-956008885-3418522649-1831038044-1853292631-2271478464";

/// How the SIDs of people start, those a company keeps in Microsoft's cloud last. Local ones and
/// those of a domain end in a number, which is smaller for the accounts Windows comes with.
const PEOPLE: &str = "S-1-5-21-";
const CLOUD_PEOPLE: &str = "S-1-12-1-";
const FIRST_PERSON: u32 = 1000;

const ACCESS_ALLOWED: u8 = 0;
const ACCESS_DENIED: u8 = 1;
const INHERIT_ONLY: u8 = 0x8;

/// What Windows says of a drive letter. What only a fixed disk is asked is empty for others.
#[derive(Debug, Clone, Default)]
pub(super) struct Drive {
    /// What the letter stands for, such as `\Device\HarddiskVolume3`.
    pub device: String,
    /// `GetDriveTypeW`'s answer.
    pub kind: u32,
    pub file_system: String,
    /// `GetVolumeInformationW`'s flags.
    pub flags: u32,
    pub available_bytes: u64,
    /// Windows says of no letter what it stands for; everything else here is empty then.
    pub is_hidden: bool,
}

/// How the names of volumes on this computer's disks start; a number follows.
const VOLUME: &str = r"\Device\HarddiskVolume";

impl Drive {
    /// Whether the letter stands for a volume on a fixed disk.
    pub fn is_volume(&self) -> bool {
        self.kind == DRIVE_FIXED
            && self.device.strip_prefix(VOLUME).is_some_and(|number| {
                !number.is_empty() && number.bytes().all(|digit| digit.is_ascii_digit())
            })
    }

    /// Whether it stands for a folder, as `SUBST` makes it, or goes on into one.
    fn is_alias(&self) -> bool {
        self.device.starts_with(r"\??\") || self.device.starts_with(VOLUME)
    }
}

/// An entry of a folder's access list.
#[derive(Debug, Clone)]
pub(super) struct Entry {
    pub kind: u8,
    pub flags: u8,
    /// This and the SID are read for the entries that allow something.
    pub mask: u32,
    pub sid: String,
}

impl Entry {
    pub fn is_allowed(&self) -> bool {
        self.kind == ACCESS_ALLOWED
    }
}

/// Whether `error`, met when asking what a letter stands for, is about every letter and not only
/// that one: asking the same of the system drive is refused, too.
pub(super) fn are_letters_hidden(
    error: &io::Error,
    ask_system_drive: impl FnOnce() -> io::Result<String>,
) -> bool {
    let is_refused = |error: &io::Error| error.raw_os_error() == Some(ERROR_ACCESS_DENIED);
    is_refused(error) && ask_system_drive().is_err_and(|error| is_refused(&error))
}

/// Whether the drive at `root` can hold accounts' disks.
pub(super) fn judge(root: &str, drive: &Drive) -> Result<(), DiskFolderRefusal> {
    let path = PathBuf::from(root);
    match drive.kind {
        _ if drive.is_hidden => return Err(DiskFolderRefusal::DrivesHidden { path }),
        _ if drive.device.is_empty() => return Err(DiskFolderRefusal::DiskMissing { path }),
        DRIVE_FIXED if drive.is_volume() => {}
        DRIVE_FIXED if drive.is_alias() => return Err(DiskFolderRefusal::DriveAlias { path }),
        DRIVE_FIXED | DRIVE_CDROM | DRIVE_RAMDISK => {
            return Err(DiskFolderRefusal::UnsupportedDrive { path });
        }
        DRIVE_REMOTE => return Err(DiskFolderRefusal::Network { path }),
        DRIVE_REMOVABLE => return Err(DiskFolderRefusal::Removable { path }),
        _ => return Err(DiskFolderRefusal::DiskMissing { path }),
    }
    let needed = FILE_PERSISTENT_ACLS | FILE_SUPPORTS_SPARSE_FILES;
    if drive.flags & needed != needed {
        return Err(DiskFolderRefusal::FileSystem {
            path,
            file_system: drive.file_system.clone(),
        });
    }
    if drive.flags & FILE_READ_ONLY_VOLUME != 0 {
        return Err(DiskFolderRefusal::ReadOnly { path });
    }
    Ok(())
}

/// Whether BitLocker keeps a drive's contents from whoever takes the disk, by the state Explorer
/// shows. While it is suspended the key lies open, but only until the next restart or so.
pub(super) fn is_encrypted(state: i32) -> Option<bool> {
    match state {
        // On, being encrypted, suspended, and locked.
        1 | 3 | 5 | 6 => Some(true),
        // Off, being decrypted, impossible, and waiting for an account that keeps the key.
        2 | 4 | 7 | 8 => Some(false),
        _ => None,
    }
}

/// Whether a name on Windows's list of profiles is that of a person other than `user`.
pub(super) fn is_someone_else(profile: &str, user: &str) -> bool {
    let sid = profile.strip_suffix(".bak").unwrap_or(profile);
    let number = sid
        .strip_prefix(PEOPLE)
        .and_then(|rest| rest.rsplit('-').next()?.parse::<u32>().ok());
    sid != user
        && (sid.starts_with(CLOUD_PEOPLE) || number.is_some_and(|number| number >= FIRST_PERSON))
}

/// Whether `path`, an open drive root's own name, is that of a volume: `\\?\Volume{GUID}\`.
pub(super) fn is_volume_root(path: &str) -> bool {
    let guid = path
        .strip_prefix(r"\\?\Volume{")
        .and_then(|rest| rest.strip_suffix(r"}\"));
    guid.is_some_and(|guid| guid.len() == 36 && uuid::Uuid::try_parse(guid).is_ok())
}

/// Whether nobody but `user`, administrators and Windows itself can change, rename or replace a
/// folder above a location. `entries` is its access list; `None` lets everyone do anything.
pub(super) fn is_safe(
    owner: &str,
    entries: Option<&[Entry]>,
    user: &str,
    is_drive_root: bool,
) -> bool {
    let is_trusted = |sid: &str| [user, SYSTEM, ADMINISTRATORS, TRUSTED_INSTALLER].contains(&sid);
    let forbidden = if is_drive_root {
        DRIVE_WRITE_MASK
    } else {
        FOLDER_WRITE_MASK
    };
    is_trusted(owner)
        && entries.is_some_and(|entries| {
            entries.iter().all(|entry| match entry.kind {
                ACCESS_DENIED => true,
                ACCESS_ALLOWED => {
                    // What only goes to new files and folders says nothing about the folder itself.
                    entry.flags & INHERIT_ONLY != 0
                        || entry.mask & forbidden == 0
                        || is_trusted(&entry.sid)
                }
                _ => false,
            })
        })
}

#[cfg(test)]
#[path = "windows_rules_tests.rs"]
mod tests;
