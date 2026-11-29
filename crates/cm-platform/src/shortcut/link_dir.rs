//! The folder holding the links: it must belong to the user, and nobody else may change it.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::{Path, PathBuf};

use nix::unistd::{AccessFlags, access, geteuid};
use thiserror::Error;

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

/// Checks that links can go in `dir` without creating anything: an existing folder must belong
/// to this user and be writable by nobody else; a missing one must be creatable.
pub fn check_link_dir(dir: &Path) -> Result<(), LinkDirError> {
    match fs::metadata(dir) {
        Ok(metadata) => check_existing_dir(dir, &metadata),
        Err(error)
            if matches!(
                error.kind(),
                io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
            ) =>
        {
            let existing = dir
                .ancestors()
                .skip(1)
                .find(|ancestor| ancestor.exists())
                .unwrap_or(Path::new("/"));
            if !existing.is_dir() {
                return Err(LinkDirError::NotADirectory {
                    path: existing.to_owned(),
                });
            }
            writable(existing)
        }
        Err(source) => Err(LinkDirError::NotWritable {
            path: dir.to_owned(),
            source,
        }),
    }
}

/// Creates `dir` and its missing parents (mode 0755) after checking it as
/// [`check_link_dir`] does, then checks what is there now: something else may have created it
/// in the meantime.
pub fn prepare_link_dir(dir: &Path) -> Result<(), LinkDirError> {
    check_link_dir(dir)?;
    DirBuilder::new()
        .recursive(true)
        .mode(0o755)
        .create(dir)
        .map_err(|source| LinkDirError::NotWritable {
            path: dir.to_owned(),
            source,
        })?;
    check_link_dir(dir)
}

fn check_existing_dir(dir: &Path, metadata: &fs::Metadata) -> Result<(), LinkDirError> {
    let path = dir.to_owned();
    if !metadata.is_dir() {
        return Err(LinkDirError::NotADirectory { path });
    }
    if metadata.uid() != geteuid().as_raw() {
        return Err(LinkDirError::NotOwned { path });
    }
    if metadata.mode() & 0o022 != 0 {
        return Err(LinkDirError::WritableByOthers { path });
    }
    writable(dir)
}

fn writable(dir: &Path) -> Result<(), LinkDirError> {
    access(dir, AccessFlags::W_OK | AccessFlags::X_OK).map_err(|errno| LinkDirError::NotWritable {
        path: dir.to_owned(),
        source: errno.into(),
    })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn link_folders_must_be_private_to_the_user() {
        let temporary = tempfile::TempDir::new().unwrap();
        let bin = temporary.path();
        assert!(check_link_dir(bin).is_ok());
        let nested = bin.join("a/b");
        assert!(check_link_dir(&nested).is_ok());
        prepare_link_dir(&nested).unwrap();
        // 0o755 under the usual umask; a stricter umask only takes bits away.
        assert_eq!(fs::metadata(&nested).unwrap().mode() & 0o722, 0o700);

        let shared = bin.join("shared");
        fs::create_dir(&shared).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o777)).unwrap();
        assert!(matches!(
            check_link_dir(&shared),
            Err(LinkDirError::WritableByOthers { .. })
        ));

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
        assert!(check_link_dir(Path::new("/System/cm-test-bin")).is_err());
    }
}
