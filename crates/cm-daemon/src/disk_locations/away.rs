//! Why the folder with accounts' disks can't be reached, told apart the way people need it: a
//! disk that is not connected, a folder that is gone, macOS refusing the background service,
//! the folder's own permissions.

use std::error::Error;
use std::io;
use std::path::Path;

use cm_platform::{FolderError, inspect_folder, os_error_code};
use cm_proto::{ApiError, DiskMissing, DiskMissingCause, ErrorCode, OsError};
use jiff::Timestamp;

/// macOS refused this program whatever the folder's permissions say. Windows has no such error.
const EPERM: i32 = 1;

/// The system's errors for a disk that was pulled out while its folders were still listed.
#[cfg(unix)]
const UNPLUGGED: &[i32] = &[libc::ENXIO, libc::ENODEV];
/// `ERROR_NOT_READY`, `_DEV_NOT_EXIST`, `_NO_SUCH_DEVICE`, `_NO_MEDIA_IN_DRIVE`,
/// `_DEVICE_NOT_CONNECTED` and `_DEVICE_REMOVED`.
#[cfg(windows)]
const UNPLUGGED: &[i32] = &[21, 55, 433, 1112, 1167, 1617];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Away {
    cause: DiskMissingCause,
    os_error: Option<OsError>,
}

impl Away {
    /// What [`Self::error`] says before the folder. A task that stopped for it is known by these
    /// words, here and on phones: they never change.
    pub(crate) const WORDS: &'static str =
        "the folder with the account's Linux disk can't be reached";

    /// What `error` means, met at the location `root` or at a disk in it. Blocking: a missing
    /// folder is told from a missing disk by looking.
    pub(super) fn at(root: &Path, error: &io::Error) -> Self {
        let error = first_cause(error);
        match Self::told_by(error) {
            Self {
                cause: DiskMissingCause::NotConnected,
                ..
            } if error.kind() == io::ErrorKind::NotFound && !is_disk_gone(root) => {
                Self::plain(DiskMissingCause::FolderMissing)
            }
            told => told,
        }
    }

    /// What `error` alone says, without touching the disk: what was there a moment ago and is
    /// not found any more went with its disk.
    pub(crate) fn told_by(error: &io::Error) -> Self {
        let error = first_cause(error);
        let cause = match error.kind() {
            io::ErrorKind::NotFound => DiskMissingCause::NotConnected,
            _ if error
                .raw_os_error()
                .is_some_and(|code| UNPLUGGED.contains(&code)) =>
            {
                DiskMissingCause::NotConnected
            }
            // Something is there, but not what Claude Manager made.
            io::ErrorKind::InvalidData
            | io::ErrorKind::InvalidInput
            | io::ErrorKind::NotADirectory => DiskMissingCause::FolderMissing,
            io::ErrorKind::PermissionDenied if error.raw_os_error() == Some(EPERM) => {
                DiskMissingCause::Refused
            }
            io::ErrorKind::PermissionDenied => DiskMissingCause::NoPermission,
            _ => DiskMissingCause::Unreadable,
        };
        match cause {
            DiskMissingCause::NotConnected | DiskMissingCause::FolderMissing => Self::plain(cause),
            _ => Self {
                cause,
                os_error: Some(OsError {
                    code: os_error_code(error),
                    message: error.to_string(),
                }),
            },
        }
    }

    /// What was found, as clients heard of it.
    pub(super) fn seen(missing: &DiskMissing) -> Self {
        Self {
            cause: missing.cause,
            os_error: missing.os_error.clone(),
        }
    }

    /// The disk did not answer in time.
    pub(super) fn unanswered() -> Self {
        Self::told_by(&io::ErrorKind::TimedOut.into())
    }

    /// Another location is at its path, so another disk is.
    pub(super) fn replaced() -> Self {
        Self::plain(DiskMissingCause::NotConnected)
    }

    fn plain(cause: DiskMissingCause) -> Self {
        Self {
            cause,
            os_error: None,
        }
    }

    pub(super) fn missing(&self, root: &Path, since: Timestamp) -> DiskMissing {
        DiskMissing {
            path: root.display().to_string(),
            cause: self.cause,
            since,
            os_error: self.os_error.clone(),
        }
    }

    /// Why `account` (`claudeN`), whose disk is in the location `root`, can't start.
    pub(crate) fn error(&self, account: &str, root: &Path) -> ApiError {
        let error = ApiError::new(
            ErrorCode::DiskMissing,
            format!("{}: {}", Self::WORDS, root.display()),
        )
        .with_param("account", account)
        .with_param("path", root.display())
        .with_param("reason", reason(self.cause));
        match &self.os_error {
            Some(os_error) => error.with_param("code", &os_error.code),
            None => error,
        }
    }
}

/// The system's own error in `error`, which others may have wrapped on the way here.
fn first_cause(error: &io::Error) -> &io::Error {
    let mut inside = error.get_ref().map(|inner| inner as &(dyn Error + 'static));
    while let Some(inner) = inside {
        if let Some(found) = inner.downcast_ref() {
            return first_cause(found);
        }
        inside = inner.source();
    }
    error
}

/// `cause` as errors name it in `reason`, and as the log does.
pub(super) fn reason(cause: DiskMissingCause) -> &'static str {
    match cause {
        DiskMissingCause::NotConnected => "not_connected",
        DiskMissingCause::FolderMissing => "folder_missing",
        DiskMissingCause::Refused => "refused",
        DiskMissingCause::NoPermission => "no_permission",
        DiskMissingCause::Unreadable => "unreadable",
    }
}

/// Whether the disk `path` belongs on is not connected.
fn is_disk_gone(path: &Path) -> bool {
    let is_drive_gone = path
        .ancestors()
        .last()
        .is_some_and(|drive| matches!(drive.try_exists(), Ok(false)));
    is_drive_gone
        || matches!(
            inspect_folder(path),
            Err(FolderError::Missing {
                is_disk_missing: true,
                ..
            })
        )
}

#[cfg(test)]
mod tests {
    use cm_instance::InstanceError;

    use super::*;

    fn cause(error: io::Error) -> DiskMissingCause {
        Away::told_by(&error).cause
    }

    #[test]
    #[cfg(unix)]
    fn a_refusal_and_missing_permissions_are_told_apart() {
        let system = |code| io::Error::from_raw_os_error(code);
        assert_eq!(cause(system(libc::EPERM)), DiskMissingCause::Refused);
        assert_eq!(cause(system(libc::EACCES)), DiskMissingCause::NoPermission);
        // The folder has another owner, or lets others in: no error of the system's.
        assert_eq!(
            cause(io::ErrorKind::PermissionDenied.into()),
            DiskMissingCause::NoPermission
        );
        let refused = Away::told_by(&system(libc::EPERM));
        assert_eq!(refused.os_error.unwrap().code, "EPERM");
    }

    #[test]
    #[cfg(unix)]
    fn a_disk_that_was_pulled_out_is_not_connected() {
        for code in [libc::ENOENT, libc::ENXIO, libc::ENODEV] {
            let away = Away::told_by(&io::Error::from_raw_os_error(code));
            assert_eq!(away, Away::plain(DiskMissingCause::NotConnected), "{code}");
        }
        assert_eq!(
            cause(io::Error::from_raw_os_error(libc::EIO)),
            DiskMissingCause::Unreadable
        );
    }

    #[test]
    fn no_answer_and_a_damaged_marker_have_causes_of_their_own() {
        assert_eq!(Away::unanswered().cause, DiskMissingCause::Unreadable);
        assert_eq!(
            Away::unanswered().os_error.unwrap().code,
            "TimedOut",
            "said for the details"
        );
        assert_eq!(
            cause(io::ErrorKind::InvalidData.into()),
            DiskMissingCause::FolderMissing
        );
    }

    #[test]
    fn a_wrapped_error_tells_what_the_one_inside_does() {
        for (kind, told) in [
            (io::ErrorKind::NotFound, DiskMissingCause::NotConnected),
            (
                io::ErrorKind::PermissionDenied,
                DiskMissingCause::NoPermission,
            ),
        ] {
            let missing = InstanceError::DiskLocationMissing {
                root: "/Volumes/T7/Claude Manager Linux".into(),
                source: io::Error::other(io::Error::from(kind)),
            };
            assert_eq!(cause(io::Error::other(missing)), told);
        }
        assert_eq!(
            cause(io::Error::other("nothing inside")),
            DiskMissingCause::Unreadable
        );
    }

    #[test]
    fn a_folder_gone_from_a_disk_that_is_there_is_told_from_a_missing_disk() {
        let disk = tempfile::TempDir::new().unwrap();
        let gone = io::Error::from(io::ErrorKind::NotFound);
        let folder = Away::at(&disk.path().join("Claude Manager Linux"), &gone);
        assert_eq!(folder.cause, DiskMissingCause::FolderMissing);
        #[cfg(target_os = "macos")]
        {
            let away = Path::new("/Volumes/No Such Disk/Claude Manager Linux");
            assert_eq!(Away::at(away, &gone).cause, DiskMissingCause::NotConnected);
        }
    }

    #[test]
    fn errors_name_the_account_the_folder_and_the_reason() {
        let error =
            Away::replaced().error("claude1", Path::new("/Volumes/T7/Claude Manager Linux"));
        assert_eq!(error.code, ErrorCode::DiskMissing);
        assert_eq!(error.param("account"), Some("claude1"));
        assert_eq!(
            error.param("path"),
            Some("/Volumes/T7/Claude Manager Linux")
        );
        assert_eq!(error.param("reason"), Some("not_connected"));
        assert_eq!(error.param("code"), None);
    }
}
