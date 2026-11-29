//! The folder holding the commands: a real folder, never a reparse point, that only the user,
//! SYSTEM, and administrators can change.

use std::fs::{self, Metadata, OpenOptions};
use std::io;
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use thiserror::Error;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE,
};

use crate::windows::file_acl;
use crate::{is_reparse, path_list};

#[derive(Debug, Error)]
pub enum LinkDirError {
    #[error("{} is not a folder", path.display())]
    NotADirectory { path: PathBuf },
    #[error("{} belongs to another user", path.display())]
    NotOwned { path: PathBuf },
    #[error("other users can change {}", path.display())]
    WritableByOthers { path: PathBuf },
    #[error("{} can't be written", path.display())]
    NotWritable {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

impl LinkDirError {
    pub fn path(&self) -> &Path {
        match self {
            Self::NotADirectory { path }
            | Self::NotOwned { path }
            | Self::WritableByOthers { path }
            | Self::NotWritable { path, .. } => path,
        }
    }
}

/// Checks that commands can go in `dir` without creating anything: an existing folder must
/// belong to this user (or to SYSTEM or administrators) and be changeable by nobody else; a
/// missing one needs a folder as its nearest existing parent.
pub fn check_link_dir(dir: &Path) -> Result<(), LinkDirError> {
    match fs::symlink_metadata(dir) {
        Ok(metadata) => check_existing_dir(dir, &metadata),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            let Some(existing) = dir
                .ancestors()
                .skip(1)
                .find(|ancestor| fs::symlink_metadata(ancestor).is_ok())
            else {
                return Err(not_writable(dir)(error));
            };
            if existing.is_dir() {
                Ok(())
            } else {
                Err(LinkDirError::NotADirectory {
                    path: existing.to_owned(),
                })
            }
        }
        Err(error) => Err(not_writable(dir)(error)),
    }
}

/// Creates `dir` and its missing parents after checking it as [`check_link_dir`] does, then
/// checks what is there now, since something else may have created it in the meantime.
/// Temporary files that an interrupted change left in it are deleted.
pub fn prepare_link_dir(dir: &Path) -> Result<(), LinkDirError> {
    check_link_dir(dir)?;
    fs::create_dir_all(dir).map_err(not_writable(dir))?;
    check_link_dir(dir)?;
    remove_leftovers(dir);
    Ok(())
}

fn check_existing_dir(dir: &Path, metadata: &Metadata) -> Result<(), LinkDirError> {
    let not_a_directory = || LinkDirError::NotADirectory {
        path: dir.to_owned(),
    };
    if !metadata.is_dir() || is_reparse(metadata) {
        return Err(not_a_directory());
    }
    let folder = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(dir)
        .map_err(not_writable(dir))?;
    let metadata = folder.metadata().map_err(not_writable(dir))?;
    if !metadata.is_dir() || is_reparse(&metadata) {
        return Err(not_a_directory());
    }
    file_acl::check(&folder, file_acl::Policy::Owned).map_err(|error| {
        // The check refuses both another owner and a foreign writer the same way.
        if error.kind() == io::ErrorKind::PermissionDenied {
            LinkDirError::WritableByOthers {
                path: dir.to_owned(),
            }
        } else {
            not_writable(dir)(error)
        }
    })
}

/// Deletes copies an interrupted change left behind, and replaced copies that were still
/// running when they were replaced. Those still running stay until next time.
fn remove_leftovers(dir: &Path) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let is_leftover = entry.file_type().is_ok_and(|kind| kind.is_file())
            && entry
                .file_name()
                .to_str()
                .is_some_and(path_list::is_leftover);
        if is_leftover && fs::remove_file(entry.path()).is_ok() {
            tracing::debug!(file = ?entry.file_name(), "removed a leftover command file");
        }
    }
}

fn not_writable(path: &Path) -> impl Fn(io::Error) -> LinkDirError + '_ {
    move |source| LinkDirError::NotWritable {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_folders_must_be_real_folders() {
        let temporary = tempfile::TempDir::new().unwrap();
        let bin = temporary.path();
        assert!(check_link_dir(bin).is_ok());
        let nested = bin.join(r"a\b");
        assert!(check_link_dir(&nested).is_ok());
        prepare_link_dir(&nested).unwrap();
        assert!(nested.is_dir());

        let file = bin.join("file");
        fs::write(&file, "x").unwrap();
        assert!(matches!(
            check_link_dir(&file),
            Err(LinkDirError::NotADirectory { .. })
        ));
        assert!(matches!(
            check_link_dir(&file.join("below")),
            Err(LinkDirError::NotADirectory { .. })
        ));
    }

    #[test]
    fn preparing_tidies_up_only_leftovers() {
        let temporary = tempfile::TempDir::new().unwrap();
        let bin = temporary.path().join("bin");
        fs::create_dir(&bin).unwrap();
        let leftover = bin.join(".claude1.exe.claude-manager-retired-1-2-3");
        let mine = bin.join(".claude1.exe.notes");
        fs::write(&leftover, "old").unwrap();
        fs::write(&mine, "keep").unwrap();
        fs::create_dir(bin.join(".claude2.exe.claude-manager-new-1")).unwrap();
        prepare_link_dir(&bin).unwrap();
        assert!(!leftover.exists());
        assert!(mine.exists());
        assert!(bin.join(".claude2.exe.claude-manager-new-1").is_dir());
    }
}
