//! The folder picker that answers Claude Desktop's folder chooser (`docs/claude-desktop.md`
//! 〈選資料夾〉): its page lists this computer's folders, the account's shared folders and
//! Linux's own, and the person's choice goes back to Linux as Linux paths. A folder of this
//! computer that the account cannot see yet is shared first, and only when the page says so
//! (its button reads "share and choose"). Paths never reach the log.

mod answer;
pub(crate) mod commands;
#[cfg(windows)]
mod drives;
mod listing;
mod names;
mod places;

use std::path::{Path, PathBuf};

use cm_proto::{ApiError, ErrorCode};

/// A path as people and the daemon write it: without Windows' `\\?\` prefix.
fn shown(path: &Path) -> String {
    let text = path.to_string_lossy();
    #[cfg(windows)]
    if let Some(rest) = text.strip_prefix(r"\\?\")
        && rest.as_bytes().get(1) == Some(&b':')
    {
        return rest.to_owned();
    }
    text.into_owned()
}

/// The folder at `path` as it really is (links resolved); blocking.
fn resolve_folder(path: &str) -> Result<PathBuf, ApiError> {
    let path = Path::new(path);
    if !path.is_absolute() || path.as_os_str().len() > crate::commands::host::MAX_PATH_BYTES {
        return Err(ApiError::invalid_request(
            "the folder must be an absolute path",
        ));
    }
    let resolved = std::fs::canonicalize(path).map_err(|error| folder_error(&error))?;
    if !resolved.is_dir() {
        return Err(ApiError::new(ErrorCode::NotADirectory, "not a folder"));
    }
    Ok(resolved)
}

fn folder_error(error: &std::io::Error) -> ApiError {
    match error.kind() {
        std::io::ErrorKind::NotFound => ApiError::new(ErrorCode::FolderMissing, "no such folder"),
        std::io::ErrorKind::PermissionDenied => {
            ApiError::new(ErrorCode::FolderAccessDenied, "the folder cannot be read")
        }
        std::io::ErrorKind::NotADirectory => {
            ApiError::new(ErrorCode::NotADirectory, "not a folder")
        }
        _ => ApiError::internal("the folder could not be read"),
    }
}
