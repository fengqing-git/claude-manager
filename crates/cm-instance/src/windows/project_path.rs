//! Windows path checks use the canonical path and identity from one open handle.
use crate::folder_rules::FolderRules;
use crate::spec::Project;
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

pub(crate) fn verify_project(project: &Project, rules: &FolderRules) -> Result<PathBuf, Rejection> {
    let path = &project.path;
    let text = path.to_str().ok_or(Rejection::NotUtf8)?;
    if text.chars().any(char::is_control) {
        return Err(Rejection::ControlCharacter);
    }
    if !path.is_absolute() {
        return Err(Rejection::Relative);
    }
    rules.check(path)?;
    let found = cm_platform::inspect_folder(path)
        .map_err(|error| Rejection::Unavailable(io::Error::other(error)))?;
    if Path::new(&found.path) != path {
        return Err(Rejection::Changed);
    }
    let identity = crate::spec::FolderIdentity {
        file_id: found.identity.file_id,
        birth_ns: found.identity.birth_ns,
    };
    if !project.identity.matches(&identity) {
        return Err(Rejection::Replaced);
    }
    Ok(path.clone())
}

pub(crate) fn canonical_dir(path: &Path) -> Result<PathBuf, Rejection> {
    let found = cm_platform::inspect_folder(path)
        .map_err(|error| Rejection::Unavailable(io::Error::other(error)))?;
    if found.path.chars().any(char::is_control) {
        return Err(Rejection::ControlCharacter);
    }
    Ok(PathBuf::from(found.path))
}
