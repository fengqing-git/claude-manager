//! Turning failures to change the links or a startup file into protocol errors. Paths in them
//! are spelled from the home folder.

use std::path::Path;

use cm_platform::{LinkDirError, LinkError, ShellFileError};
use cm_proto::{ApiError, ErrorCode};

use super::tilde;
use crate::errors::{Chain, internal};

pub(super) fn conflict(command: &str, path: &Path, home: &Path) -> ApiError {
    ApiError::new(
        ErrorCode::ShortcutConflict,
        "a file that Claude Manager did not make has the command's name",
    )
    .with_param("command", command)
    .with_param("path", tilde(path, home))
}

pub(super) fn link_error(error: LinkError, command: &str, home: &Path) -> ApiError {
    match error {
        LinkError::Conflict { path } => conflict(command, &path, home),
        other @ LinkError::Io { .. } => internal("could not change a terminal command", &other),
    }
}

pub(super) fn dir_error(error: &LinkDirError, home: &Path) -> ApiError {
    tracing::warn!(error = %Chain(error), "the folder for the terminal commands is not usable");
    ApiError::new(ErrorCode::ShortcutDirNotWritable, error.to_string())
        .with_param("dir", tilde(error.path(), home))
}

pub(super) fn shell_file_error(
    error: &ShellFileError,
    file: &Path,
    dir: &Path,
    home: &Path,
) -> ApiError {
    tracing::warn!(error = %Chain(error), "could not change a shell startup file");
    ApiError::new(ErrorCode::ShellConfigNotWritable, error.to_string())
        .with_param("file", tilde(file, home))
        .with_param("dir", tilde(dir, home))
}
