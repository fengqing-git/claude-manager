//! What the daemon finds at a shared folder's path, told apart the way people need it: macOS
//! refusing the background service (`EPERM`), which a privacy setting, security software or a
//! passing refusal does; the folder's own permissions (`EACCES`); a disk that is not connected.

use std::path::Path;

use cm_model::Folder;
use cm_platform::{Denial, FolderError, inspect_folder, os_error_code};
use cm_proto::{ApiError, FolderCause, FolderIssue, FolderState, OsError};
use jiff::Timestamp;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct FolderHealth {
    pub(crate) state: FolderState,
    pub(crate) cause: Option<FolderCause>,
    pub(crate) os_error: Option<OsError>,
}

/// Whether the folder at the stored path is still the one that was shared, and why not. Blocking.
pub(crate) fn folder_health(folder: &Folder) -> FolderHealth {
    match inspect_folder(Path::new(&folder.path)) {
        Ok(info) if info.path == folder.path && info.identity == folder.identity => {
            FolderHealth::plain(FolderState::Ok)
        }
        Ok(_) => FolderHealth::plain(FolderState::Changed),
        Err(error) => FolderHealth::of_error(&error),
    }
}

impl FolderHealth {
    fn plain(state: FolderState) -> Self {
        Self {
            state,
            cause: None,
            os_error: None,
        }
    }

    pub(crate) fn of_error(error: &FolderError) -> Self {
        let state = match error {
            FolderError::Missing { .. } => FolderState::Missing,
            FolderError::NotADirectory { .. } => FolderState::Changed,
            FolderError::AccessDenied { .. }
            | FolderError::NotUtf8 { .. }
            | FolderError::Io { .. } => FolderState::Inaccessible,
        };
        Self {
            state,
            cause: cause_of(error),
            os_error: error.os_error().map(|source| OsError {
                code: os_error_code(source),
                message: source.to_string(),
            }),
        }
    }

    /// Whether the folder may come back without anyone sharing it again.
    pub(crate) fn is_unreachable(&self) -> bool {
        matches!(self.state, FolderState::Missing | FolderState::Inaccessible)
    }

    /// The view's `issue`; `since` is when the daemon's look every few seconds first found the
    /// folder unusable, and counts only while it may still come back by itself.
    pub(crate) fn issue(self, since: Option<Timestamp>) -> Option<FolderIssue> {
        let unreachable_since = since.filter(|_| self.is_unreachable());
        let issue = FolderIssue {
            cause: self.cause,
            os_error: self.os_error,
            unreachable_since,
        };
        (issue != FolderIssue::default()).then_some(issue)
    }
}

pub(crate) fn cause_of(error: &FolderError) -> Option<FolderCause> {
    match error {
        FolderError::Missing {
            is_disk_missing: true,
            ..
        } => Some(FolderCause::DiskMissing),
        FolderError::AccessDenied {
            denial: Denial::Refused,
            ..
        } => Some(FolderCause::Refused),
        FolderError::AccessDenied {
            denial: Denial::NoPermission,
            ..
        } => Some(FolderCause::NoPermission),
        FolderError::Missing { .. }
        | FolderError::NotADirectory { .. }
        | FolderError::NotUtf8 { .. }
        | FolderError::Io { .. } => None,
    }
}

/// `cause` as errors name it in `reason`, and as the log does.
pub(crate) fn reason(cause: FolderCause) -> &'static str {
    match cause {
        FolderCause::Refused => "refused",
        FolderCause::NoPermission => "no_permission",
        FolderCause::DiskMissing => "disk_missing",
    }
}

/// Says why in an error about a folder: `reason`, and the system's `errno`.
pub(crate) fn explained(
    mut error: ApiError,
    cause: Option<FolderCause>,
    errno: Option<&str>,
) -> ApiError {
    if let Some(cause) = cause {
        error = error.with_param("reason", reason(cause));
    }
    if let Some(errno) = errno {
        error = error.with_param("errno", errno);
    }
    error
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use cm_model::{FolderId, FolderIdentity};
    use cm_proto::ErrorCode;

    use super::*;

    #[cfg(unix)]
    fn denied(code: i32) -> FolderError {
        let denial = if code == libc::EACCES {
            Denial::NoPermission
        } else {
            Denial::Refused
        };
        FolderError::AccessDenied {
            path: PathBuf::from("/Volumes/Disk/app"),
            denial,
            source: std::io::Error::from_raw_os_error(code),
        }
    }

    #[test]
    #[cfg(unix)]
    fn a_refusal_and_missing_permissions_are_told_apart() {
        let refused = FolderHealth::of_error(&denied(libc::EPERM));
        assert_eq!(refused.state, FolderState::Inaccessible);
        assert_eq!(refused.cause, Some(FolderCause::Refused));
        assert_eq!(
            refused.os_error.as_ref().map(|error| error.code.as_str()),
            Some("EPERM")
        );
        let locked = FolderHealth::of_error(&denied(libc::EACCES));
        assert_eq!(locked.cause, Some(FolderCause::NoPermission));
        assert_eq!(
            locked.os_error.as_ref().map(|error| error.code.as_str()),
            Some("EACCES")
        );
    }

    #[test]
    fn a_missing_disk_is_told_from_a_missing_folder() {
        let gone = |is_disk_missing| {
            FolderHealth::of_error(&FolderError::Missing {
                path: PathBuf::from("/Volumes/Disk/app"),
                is_disk_missing,
            })
        };
        assert_eq!(gone(true).state, FolderState::Missing);
        assert_eq!(gone(true).cause, Some(FolderCause::DiskMissing));
        assert_eq!(gone(false).cause, None);
        assert_eq!(gone(false).issue(None), None, "nothing more to say");
    }

    #[test]
    #[cfg(unix)]
    fn other_failures_keep_the_system_error_without_a_cause() {
        let failed = FolderHealth::of_error(&FolderError::Io {
            path: PathBuf::from("/Volumes/Disk/app"),
            source: std::io::Error::from_raw_os_error(libc::EIO),
        });
        assert_eq!(failed.state, FolderState::Inaccessible);
        assert_eq!(failed.cause, None);
        assert_eq!(failed.os_error.map(|error| error.code), Some("EIO".into()));
    }

    #[test]
    #[cfg(unix)]
    fn unreachable_since_counts_only_while_the_folder_may_come_back() {
        let since = Timestamp::UNIX_EPOCH;
        let refused = FolderHealth::of_error(&denied(libc::EPERM)).issue(Some(since));
        assert_eq!(
            refused.and_then(|issue| issue.unreachable_since),
            Some(since)
        );
        assert_eq!(
            FolderHealth::plain(FolderState::Ok).issue(Some(since)),
            None
        );
        assert_eq!(
            FolderHealth::plain(FolderState::Changed).issue(Some(since)),
            None
        );
    }

    #[test]
    fn errors_name_the_reason_and_the_system_error() {
        let error = explained(
            ApiError::new(ErrorCode::FolderAccessDenied, "denied"),
            Some(FolderCause::Refused),
            Some("EPERM"),
        );
        assert_eq!(error.param("reason"), Some("refused"));
        assert_eq!(error.param("errno"), Some("EPERM"));
        let plain = explained(ApiError::new(ErrorCode::FolderMissing, "gone"), None, None);
        assert_eq!(plain.param("reason"), None);
    }

    #[test]
    fn a_shared_folder_that_was_replaced_has_changed() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = std::fs::canonicalize(dir.path()).unwrap();
        let folder = Folder {
            id: FolderId::generate(),
            path: path.to_str().unwrap().to_owned(),
            identity: FolderIdentity {
                file_id: 1,
                birth_ns: 1,
            },
            created_at: Timestamp::UNIX_EPOCH,
        };
        assert_eq!(folder_health(&folder).state, FolderState::Changed);
        let gone = Folder {
            path: path.join("gone").to_str().unwrap().to_owned(),
            ..folder
        };
        assert_eq!(folder_health(&gone).state, FolderState::Missing);
    }
}
