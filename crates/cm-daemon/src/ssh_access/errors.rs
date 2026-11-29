//! The errors SSH access answers with.

use std::path::Path;

use cm_platform::SshConfigError;
use cm_proto::{ApiError, ErrorCode};

use crate::errors::Chain;
use crate::shortcuts::tilde;

/// SSH access is not turned on for the account.
pub(crate) fn disabled() -> ApiError {
    ApiError::new(
        ErrorCode::SshAccessDisabled,
        "SSH access is not turned on for the account",
    )
}

/// The account is on, but what this computer's `ssh` reads no longer leads to it. Turning
/// SSH access on again writes it anew, which is what this code tells the user to do.
pub(super) fn incomplete(what: &str) -> ApiError {
    ApiError::new(
        ErrorCode::SshAccessDisabled,
        format!("the SSH settings on this computer are incomplete: {what}"),
    )
}

/// `command` is the account's command, such as `claude2`.
pub(crate) fn not_running(command: &str) -> ApiError {
    ApiError::new(ErrorCode::InstanceNotRunning, "Linux is not running")
        .with_param("account", command)
}

pub(super) fn client_missing() -> ApiError {
    ApiError::new(
        ErrorCode::SshClientMissing,
        "this computer has no ssh program",
    )
}

pub(super) fn alias_conflict(alias: &str) -> ApiError {
    ApiError::new(
        ErrorCode::SshAliasConflict,
        format!("the user's SSH settings already have a host named {alias}"),
    )
    .with_param("alias", alias)
}

/// `file` could not be used as it is; `message` says why, for logs.
pub(super) fn not_writable(file: &Path, home: &Path, message: impl Into<String>) -> ApiError {
    ApiError::new(ErrorCode::SshConfigNotWritable, message).with_param("file", tilde(file, home))
}

/// A settings file or folder that was refused or could not be written.
pub(super) fn config_error(error: &SshConfigError, home: &Path) -> ApiError {
    match error.path() {
        Some(path) => not_writable(path, home, Chain(error).to_string()),
        None => {
            // A host Claude Manager put together itself did not pass its own checks.
            tracing::error!(error = %Chain(error), "could not write the SSH settings");
            ApiError::internal("could not write the SSH settings")
        }
    }
}
