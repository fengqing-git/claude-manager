//! Windows path checks use the canonical path and identity from one open handle.
use crate::folder_rules::FolderRules;
use crate::spec::FolderIdentity;
use cm_platform::FolderError;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, thiserror::Error)]
pub enum Rejection {
    #[error("the path is not valid UTF-8")]
    NotUtf8,
    #[error("the path contains control characters")]
    ControlCharacter,
    #[error("the path is not absolute")]
    Relative,
    #[error("the folder cannot be opened")]
    Unavailable(#[source] io::Error),
    #[error("the folder has no place in Linux")]
    NoLinuxPath,
    #[error("this is one of Claude Manager's own folders, which Linux must never see")]
    Protected,
    /// Only for a running Linux: the folder inside was not known when it started.
    #[error("Claude Manager's own folder inside it can be hidden only once Linux restarts")]
    NeedsRestart,
    #[error("inside Linux the folder would cover Linux's own {0}")]
    CoversLinux(String),
    #[error("the folder is no longer at this exact path (moved, renamed or replaced by a link)")]
    Changed,
    #[error("another folder now has this path")]
    Replaced,
    #[error("the folder did not respond in time")]
    Unresponsive,
    #[error("the folder overlaps {}, which is also shared", .0.display())]
    Overlaps(PathBuf),
}

/// Whether the folder at `path` may be shared at all. A forbidden one is refused by its path
/// alone, without touching the disk.
pub(crate) fn check_allowed(path: &Path, rules: &FolderRules) -> Result<(), Rejection> {
    let text = path.to_str().ok_or(Rejection::NotUtf8)?;
    if text.chars().any(char::is_control) {
        return Err(Rejection::ControlCharacter);
    }
    if !path.is_absolute() {
        return Err(Rejection::Relative);
    }
    rules.check(path)
}

/// Blocks. Which folder is at exactly this path.
pub(crate) fn find(path: &Path) -> Result<FolderIdentity, Rejection> {
    let found = cm_platform::inspect_folder(path)
        .map_err(|error| Rejection::Unavailable(io::Error::other(error)))?;
    if Path::new(&found.path) != path {
        return Err(Rejection::Changed);
    }
    Ok(FolderIdentity {
        file_id: found.identity.file_id,
        birth_ns: found.identity.birth_ns,
    })
}

/// Blocks. The canonical path of a folder the daemon names (conversations); projects use
/// [`find`].
pub(crate) fn canonical_dir(path: &Path) -> Result<PathBuf, Rejection> {
    let found = cm_platform::inspect_folder(path)
        .map_err(|error| Rejection::Unavailable(without_path(error)))?;
    if found.path.chars().any(char::is_control) {
        return Err(Rejection::ControlCharacter);
    }
    Ok(PathBuf::from(found.path))
}

/// What the system said about a conversation folder. Whoever reads it is told which folder that
/// is; its path would name the person.
fn without_path(error: FolderError) -> io::Error {
    match error {
        FolderError::Missing { .. } => io::ErrorKind::NotFound.into(),
        FolderError::NotADirectory { .. } => io::ErrorKind::NotADirectory.into(),
        FolderError::NotUtf8 { .. } => io::ErrorKind::InvalidData.into(),
        FolderError::AccessDenied { source, .. } | FolderError::Io { source, .. } => source,
    }
}
