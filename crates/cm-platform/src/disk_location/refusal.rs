//! Why a folder can't hold accounts' Linux disks.

use std::io;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::{Denial, FolderError};

/// A reason of its own for everything that rules a folder out, with what a message about it needs.
/// `path` is the folder at fault, which may lie above the chosen one.
#[derive(Debug, Error)]
pub enum DiskFolderRefusal {
    #[error("{} is not a full path on a disk of this computer", path.display())]
    NotLocalPath { path: PathBuf },
    #[error("{} has a name that can't be used", path.display())]
    UnusableName { path: PathBuf },
    #[error("{} is too long a path", path.display())]
    PathTooLong { path: PathBuf },
    /// Windows only: QEMU gets paths in the computer's language for non-Unicode programs, and a
    /// character that language lacks turns into another one.
    #[error("{} has characters that this computer's language lacks", path.display())]
    UnsupportedCharacters { path: PathBuf },
    #[error("{} does not exist", path.display())]
    Missing { path: PathBuf },
    #[error("the disk of {} is not connected", path.display())]
    DiskMissing { path: PathBuf },
    /// Windows only: BitLocker has not been given the drive's key yet.
    #[error("{} is locked", path.display())]
    Locked { path: PathBuf },
    #[error("{} is not a folder", path.display())]
    NotAFolder { path: PathBuf },
    #[error("{} is a link", path.display())]
    Link { path: PathBuf },
    /// Windows only, as the next two and the unsafe ones: `SUBST` and the like.
    #[error("{} stands for another folder, not for a disk", path.display())]
    DriveAlias { path: PathBuf },
    /// A USB stick or a card. Windows reports external hard and solid-state disks as fixed.
    #[error("{} is a removable drive", path.display())]
    Removable { path: PathBuf },
    /// An optical drive, a RAM disk, or a drive only some program knows how to read.
    #[error("{} is not a hard or solid-state disk", path.display())]
    UnsupportedDrive { path: PathBuf },
    /// Windows only: this program may not learn what any drive letter stands for, as when another
    /// program opened it with lowered rights.
    #[error("{} is hidden from this program, like every drive", path.display())]
    DrivesHidden { path: PathBuf },
    #[error("{} is on another computer", path.display())]
    Network { path: PathBuf },
    #[error("{} is formatted as {file_system}", path.display())]
    FileSystem {
        path: PathBuf,
        /// Spelled for people, such as `exFAT`.
        file_system: String,
    },
    #[error("{} is read-only", path.display())]
    ReadOnly { path: PathBuf },
    #[error("other users can change {}", path.display())]
    UnsafeParent { path: PathBuf },
    /// The drive's own root: choosing another folder on it doesn't help.
    #[error("other users can replace everything on {}", path.display())]
    UnsafeDrive { path: PathBuf },
    /// Windows' file encryption (EFS), which new files take over from their folder: Linux runs
    /// with a sign-in that has no key for them.
    #[error("{} is encrypted by Windows", path.display())]
    EfsEncrypted { path: PathBuf },
    #[error("{} is kept in sync with a cloud service", path.display())]
    Cloud { path: PathBuf },
    /// `path` is Claude Manager's folder that holds the chosen one.
    #[error("{} is one of Claude Manager's own folders", path.display())]
    OwnFolder { path: PathBuf },
    /// `path` is the shared folder, as the rules gave it.
    #[error("accounts can see {}", path.display())]
    Shared { path: PathBuf },
    #[error("{} is there already and is not this person's location", path.display())]
    Taken { path: PathBuf },
    /// Whatever the folder's permissions say, as a privacy setting of macOS does.
    #[error("the system refused access to {}", path.display())]
    Refused {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("{} may not be opened", path.display())]
    NoPermission {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
    #[error("nothing can be made in {}", path.display())]
    NotWritable { path: PathBuf },
    #[error("{} has {available} of the {needed} bytes needed", path.display())]
    NotEnoughSpace {
        path: PathBuf,
        needed: u64,
        available: u64,
    },
    #[error("{} could not be checked", path.display())]
    Unreadable {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl DiskFolderRefusal {
    /// The reason's fixed name, which the interface chooses its text by.
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotLocalPath { .. } => "not_local_path",
            Self::UnusableName { .. } => "unusable_name",
            Self::PathTooLong { .. } => "path_too_long",
            Self::UnsupportedCharacters { .. } => "unsupported_characters",
            Self::Missing { .. } => "missing",
            Self::DiskMissing { .. } => "disk_missing",
            Self::Locked { .. } => "locked",
            Self::NotAFolder { .. } => "not_a_folder",
            Self::Link { .. } => "link",
            Self::DriveAlias { .. } => "drive_alias",
            Self::Removable { .. } => "removable",
            Self::UnsupportedDrive { .. } => "unsupported_drive",
            Self::DrivesHidden { .. } => "drives_hidden",
            Self::Network { .. } => "network",
            Self::FileSystem { .. } => "file_system",
            Self::ReadOnly { .. } => "read_only",
            Self::UnsafeParent { .. } => "unsafe_parent",
            Self::UnsafeDrive { .. } => "unsafe_drive",
            Self::EfsEncrypted { .. } => "efs_encrypted",
            Self::Cloud { .. } => "cloud",
            Self::OwnFolder { .. } => "own_folder",
            Self::Shared { .. } => "shared",
            Self::Taken { .. } => "taken",
            Self::Refused { .. } => "refused",
            Self::NoPermission { .. } => "no_permission",
            Self::NotWritable { .. } => "not_writable",
            Self::NotEnoughSpace { .. } => "not_enough_space",
            Self::Unreadable { .. } => "unreadable",
        }
    }

    pub fn path(&self) -> &Path {
        match self {
            Self::NotLocalPath { path }
            | Self::UnusableName { path }
            | Self::PathTooLong { path }
            | Self::UnsupportedCharacters { path }
            | Self::Missing { path }
            | Self::DiskMissing { path }
            | Self::Locked { path }
            | Self::NotAFolder { path }
            | Self::Link { path }
            | Self::DriveAlias { path }
            | Self::Removable { path }
            | Self::UnsupportedDrive { path }
            | Self::DrivesHidden { path }
            | Self::Network { path }
            | Self::FileSystem { path, .. }
            | Self::ReadOnly { path }
            | Self::UnsafeParent { path }
            | Self::UnsafeDrive { path }
            | Self::EfsEncrypted { path }
            | Self::Cloud { path }
            | Self::OwnFolder { path }
            | Self::Shared { path }
            | Self::Taken { path }
            | Self::Refused { path, .. }
            | Self::NoPermission { path, .. }
            | Self::NotWritable { path }
            | Self::NotEnoughSpace { path, .. }
            | Self::Unreadable { path, .. } => path,
        }
    }

    /// The system's error behind the refusal, for its details.
    pub fn os_error(&self) -> Option<&io::Error> {
        match self {
            Self::Refused { source, .. }
            | Self::NoPermission { source, .. }
            | Self::Unreadable { source, .. } => Some(source),
            _ => None,
        }
    }
}

impl From<FolderError> for DiskFolderRefusal {
    fn from(error: FolderError) -> Self {
        match error {
            FolderError::Missing {
                path,
                is_disk_missing: true,
            } => Self::DiskMissing { path },
            FolderError::Missing { path, .. } => Self::Missing { path },
            FolderError::NotADirectory { path } => Self::NotAFolder { path },
            FolderError::NotUtf8 { path } => Self::UnusableName { path },
            FolderError::AccessDenied {
                path,
                denial: Denial::Refused,
                source,
            } => Self::Refused { path, source },
            FolderError::AccessDenied {
                path,
                denial: Denial::NoPermission,
                source,
            } => Self::NoPermission { path, source },
            FolderError::Io { path, source } => Self::Unreadable { path, source },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_has_a_name_of_its_own() {
        let path = PathBuf::from("/place");
        let source = || io::Error::from_raw_os_error(5);
        let refusals = [
            DiskFolderRefusal::NotLocalPath { path: path.clone() },
            DiskFolderRefusal::UnusableName { path: path.clone() },
            DiskFolderRefusal::PathTooLong { path: path.clone() },
            DiskFolderRefusal::UnsupportedCharacters { path: path.clone() },
            DiskFolderRefusal::Missing { path: path.clone() },
            DiskFolderRefusal::DiskMissing { path: path.clone() },
            DiskFolderRefusal::Locked { path: path.clone() },
            DiskFolderRefusal::NotAFolder { path: path.clone() },
            DiskFolderRefusal::Link { path: path.clone() },
            DiskFolderRefusal::DriveAlias { path: path.clone() },
            DiskFolderRefusal::Removable { path: path.clone() },
            DiskFolderRefusal::UnsupportedDrive { path: path.clone() },
            DiskFolderRefusal::DrivesHidden { path: path.clone() },
            DiskFolderRefusal::Network { path: path.clone() },
            DiskFolderRefusal::FileSystem {
                path: path.clone(),
                file_system: "exFAT".to_owned(),
            },
            DiskFolderRefusal::ReadOnly { path: path.clone() },
            DiskFolderRefusal::UnsafeParent { path: path.clone() },
            DiskFolderRefusal::UnsafeDrive { path: path.clone() },
            DiskFolderRefusal::EfsEncrypted { path: path.clone() },
            DiskFolderRefusal::Cloud { path: path.clone() },
            DiskFolderRefusal::OwnFolder { path: path.clone() },
            DiskFolderRefusal::Shared { path: path.clone() },
            DiskFolderRefusal::Taken { path: path.clone() },
            DiskFolderRefusal::Refused {
                path: path.clone(),
                source: source(),
            },
            DiskFolderRefusal::NoPermission {
                path: path.clone(),
                source: source(),
            },
            DiskFolderRefusal::NotWritable { path: path.clone() },
            DiskFolderRefusal::NotEnoughSpace {
                path: path.clone(),
                needed: 2,
                available: 1,
            },
            DiskFolderRefusal::Unreadable {
                path: path.clone(),
                source: source(),
            },
        ];
        let mut codes: Vec<&str> = refusals.iter().map(DiskFolderRefusal::code).collect();
        codes.sort_unstable();
        codes.dedup();
        assert_eq!(codes.len(), refusals.len());
        let mut texts: Vec<String> = refusals.iter().map(ToString::to_string).collect();
        texts.sort_unstable();
        texts.dedup();
        assert_eq!(texts.len(), refusals.len());
        for refusal in &refusals {
            assert_eq!(refusal.path(), path);
            assert!(refusal.to_string().contains("/place"), "{refusal}");
        }
    }
}
