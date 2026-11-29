//! The user's own SSH settings file, `~/.ssh/config`: whether Claude Manager may change it,
//! and changing it so that a crash never leaves it half-written.

use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::SshConfigError;
use super::atomic_file::{self, Access};

/// Settings files larger than this are left alone.
const MAX_FILE_SIZE: u64 = 1024 * 1024;
/// `ssh` refuses settings that others may write.
const NEW_FILE_MODE: u32 = 0o600;

/// The file as it is now, after every check that it may be changed.
pub(super) struct UserFile {
    /// The file itself, after any links, which stay inside the home folder.
    path: PathBuf,
    /// `None` when there is no file yet.
    contents: Option<Vec<u8>>,
    mode: u32,
}

impl UserFile {
    /// Reads `file`. It may be missing, or a regular file of this user's with no other name,
    /// reached through links only if they stay inside `home`.
    pub(super) fn load(file: &Path, home: &Path) -> Result<Self, SshConfigError> {
        let home = fs::canonicalize(home).map_err(io_error(home))?;
        match fs::symlink_metadata(file) {
            Ok(_) => Self::existing(file, &home),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::missing(file, &home),
            Err(error) => Err(io_error(file)(error)),
        }
    }

    fn existing(file: &Path, home: &Path) -> Result<Self, SshConfigError> {
        let path = fs::canonicalize(file).map_err(io_error(file))?;
        if !path.starts_with(home) {
            return Err(SshConfigError::LinksOutsideHome {
                path: file.to_owned(),
                target: path,
            });
        }
        if !fs::metadata(&path).map_err(io_error(&path))?.is_file() {
            return Err(SshConfigError::NotAFile { path });
        }
        let opened = crate::open_without_links(&path).map_err(io_error(&path))?;
        let mode = check_own_file(&opened, &path)?;
        let len = opened.metadata().map_err(io_error(&path))?.len();
        let mut contents = Vec::new();
        if len <= MAX_FILE_SIZE {
            opened
                .take(MAX_FILE_SIZE + 1)
                .read_to_end(&mut contents)
                .map_err(io_error(&path))?;
        }
        if len.max(contents.len() as u64) > MAX_FILE_SIZE {
            return Err(SshConfigError::TooLarge { path });
        }
        check_writable(&path, false).map_err(io_error(&path))?;
        Ok(Self {
            path,
            contents: Some(contents),
            mode,
        })
    }

    fn missing(file: &Path, home: &Path) -> Result<Self, SshConfigError> {
        let folder = file
            .ancestors()
            .skip(1)
            .find(|ancestor| ancestor.exists())
            .unwrap_or(home);
        let real = fs::canonicalize(folder).map_err(io_error(folder))?;
        if !real.starts_with(home) {
            return Err(SshConfigError::LinksOutsideHome {
                path: file.to_owned(),
                target: real,
            });
        }
        check_writable(&real, true).map_err(io_error(&real))?;
        let path = match file.strip_prefix(folder) {
            Ok(rest) => real.join(rest),
            Err(_) => file.to_owned(),
        };
        Ok(Self {
            path,
            contents: None,
            mode: NEW_FILE_MODE,
        })
    }

    pub(super) fn exists(&self) -> bool {
        self.contents.is_some()
    }

    /// What the file holds; nothing when it is missing.
    pub(super) fn contents(&self) -> &[u8] {
        self.contents.as_deref().unwrap_or_default()
    }

    /// Replaces the file, keeping its permissions, or creates it with its folder. Refuses to
    /// grow it past the size it could be read back at.
    pub(super) fn write(&self, contents: &[u8]) -> Result<(), SshConfigError> {
        if contents.len() as u64 > MAX_FILE_SIZE {
            return Err(SshConfigError::TooLarge {
                path: self.path.clone(),
            });
        }
        if !self.exists()
            && let Some(folder) = self.path.parent()
        {
            create_settings_dir(folder).map_err(io_error(folder))?;
        }
        atomic_file::replace(&self.path, contents, Access::Mode(self.mode))
            .map_err(io_error(&self.path))
    }

    pub(super) fn delete(&self) -> Result<(), SshConfigError> {
        atomic_file::remove_if_present(&self.path).map_err(io_error(&self.path))
    }
}

/// Refuses a file of another user's and one with other names, which a rename would split
/// from them. Returns the permission bits to keep.
#[cfg(unix)]
fn check_own_file(file: &File, path: &Path) -> Result<u32, SshConfigError> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata().map_err(io_error(path))?;
    if metadata.uid() != nix::unistd::geteuid().as_raw() {
        return Err(SshConfigError::NotOwned {
            path: path.to_owned(),
        });
    }
    if metadata.nlink() > 1 {
        return Err(SshConfigError::HardLinked {
            path: path.to_owned(),
        });
    }
    Ok(metadata.mode() & 0o7777)
}

/// Windows: also refuses a file other users may change, as its `ssh` does.
#[cfg(windows)]
fn check_own_file(file: &File, path: &Path) -> Result<u32, SshConfigError> {
    if crate::file_link_count(file).map_err(io_error(path))? > 1 {
        return Err(SshConfigError::HardLinked {
            path: path.to_owned(),
        });
    }
    match crate::check_owned_file(file) {
        Ok(()) => Ok(NEW_FILE_MODE),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            Err(SshConfigError::NotOwned {
                path: path.to_owned(),
            })
        }
        Err(error) => Err(io_error(path)(error)),
    }
}

#[cfg(unix)]
fn check_writable(path: &Path, is_folder: bool) -> io::Result<()> {
    use nix::unistd::{AccessFlags, access};
    let flags = if is_folder {
        AccessFlags::W_OK | AccessFlags::X_OK
    } else {
        AccessFlags::W_OK
    };
    access(path, flags).map_err(io::Error::from)
}

/// Windows has no cheap question to ask; the write itself answers.
#[cfg(windows)]
fn check_writable(path: &Path, is_folder: bool) -> io::Result<()> {
    if is_folder && !fs::metadata(path)?.is_dir() {
        return Err(io::ErrorKind::NotADirectory.into());
    }
    Ok(())
}

/// Creates `~/.ssh` the way `ssh` itself would, for the user alone.
fn create_settings_dir(path: &Path) -> io::Result<()> {
    let mut builder = fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder.create(path)
}

/// `folder` is where the settings are kept: missing, or inside `home` after any links.
pub(super) fn check_settings_dir(folder: &Path, home: &Path) -> Result<(), SshConfigError> {
    let real = match fs::canonicalize(folder) {
        Ok(real) => real,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(io_error(folder)(error)),
    };
    let home = fs::canonicalize(home).map_err(io_error(home))?;
    if real.starts_with(&home) {
        Ok(())
    } else {
        Err(SshConfigError::LinksOutsideHome {
            path: folder.to_owned(),
            target: real,
        })
    }
}

pub(super) fn io_error(path: &Path) -> impl Fn(io::Error) -> SshConfigError + '_ {
    move |source| SshConfigError::Io {
        path: path.to_owned(),
        source,
    }
}
