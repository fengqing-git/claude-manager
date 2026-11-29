//! The shell startup file that gets the `PATH` block, only with the user's consent: which file,
//! whether it may be changed, and changing it safely.

use std::fs::{self, DirBuilder, OpenOptions, Permissions};
use std::io::{self, Read, Write};
use std::os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use nix::unistd::{AccessFlags, access, geteuid};
use thiserror::Error;

use super::path_block::{with_block, without_block};
use super::{remove_if_present, sibling};
use crate::shell::ShellKind;

/// Startup files larger than this are left alone.
const MAX_FILE_SIZE: u64 = 1024 * 1024;
const NEW_FILE_MODE: u32 = 0o644;
const FISH_FILE: &str = "claude-manager.fish";

#[derive(Debug, Error)]
pub enum ShellFileError {
    #[error("{} links to {}, outside the home folder", path.display(), target.display())]
    LinksOutsideHome { path: PathBuf, target: PathBuf },
    #[error("{} is not a regular file", path.display())]
    NotAFile { path: PathBuf },
    #[error("{} belongs to another user", path.display())]
    NotOwned { path: PathBuf },
    #[error("{} is larger than 1 MiB", path.display())]
    TooLarge { path: PathBuf },
    /// Writing a new copy in its place would split it from its other names.
    #[error("{} has other hard links", path.display())]
    HardLinked { path: PathBuf },
    #[error("could not read or write {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// The startup file that gets the block: `.zshrc` for zsh (in `ZDOTDIR` when the shell
/// reported one as `config_dir`), the login file bash actually reads, and a file of its own in
/// fish's `conf.d`.
pub fn startup_file(kind: ShellKind, home: &Path, config_dir: Option<&Path>) -> PathBuf {
    match kind {
        ShellKind::Zsh => config_dir.unwrap_or(home).join(".zshrc"),
        // A login bash reads only the first of these that exists, so creating
        // .bash_profile next to an existing .profile would silently disable it.
        ShellKind::Bash => [".bash_profile", ".bash_login", ".profile"]
            .iter()
            .map(|name| home.join(name))
            .find(|path| fs::symlink_metadata(path).is_ok())
            .unwrap_or_else(|| home.join(".bash_profile")),
        ShellKind::Fish => config_dir
            .map_or_else(|| home.join(".config/fish"), Path::to_path_buf)
            .join("conf.d")
            .join(FISH_FILE),
    }
}

/// Checks that the block could go into `file` without changing anything: the file is missing
/// (and could be created), or is a regular file of this user's, possibly reached through links
/// that stay inside `home`.
pub fn check_shell_file(file: &Path, home: &Path) -> Result<(), ShellFileError> {
    resolve(file, home).map(drop)
}

/// Appends `block` to `file`, creating the file and its folder when missing; does nothing when
/// the block is there already. Returns whether the file was created.
pub fn add_path_block(file: &Path, block: &str, home: &Path) -> Result<bool, ShellFileError> {
    let target = resolve(file, home)?;
    let contents = match target.mode {
        Some(_) => read_limited(&target.path).map_err(io_error(&target.path))?,
        None => Vec::new(),
    };
    let Some(updated) = with_block(&contents, block) else {
        return Ok(false);
    };
    if target.mode.is_none()
        && let Some(parent) = target.path.parent()
    {
        DirBuilder::new()
            .recursive(true)
            .mode(0o755)
            .create(parent)
            .map_err(io_error(parent))?;
    }
    let mode = target.mode.unwrap_or(NEW_FILE_MODE);
    write_atomically(&target.path, &updated, mode).map_err(io_error(&target.path))?;
    Ok(target.mode.is_none())
}

/// Removes `block` from `file`, leaving every other byte as it was. With `delete_if_empty`, a
/// file that ends up empty is deleted. Returns whether the block was there.
pub fn remove_path_block(
    file: &Path,
    block: &str,
    home: &Path,
    delete_if_empty: bool,
) -> Result<bool, ShellFileError> {
    match fs::symlink_metadata(file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(io_error(file)(error)),
        Ok(_) => {}
    }
    let target = resolve(file, home)?;
    let contents = read_limited(&target.path).map_err(io_error(&target.path))?;
    let Some(updated) = without_block(&contents, block) else {
        return Ok(false);
    };
    if updated.is_empty() && delete_if_empty {
        fs::remove_file(&target.path).map_err(io_error(&target.path))?;
    } else {
        let mode = target.mode.unwrap_or(NEW_FILE_MODE);
        write_atomically(&target.path, &updated, mode).map_err(io_error(&target.path))?;
    }
    Ok(true)
}

/// The file to change; `mode` is `None` when it does not exist yet.
struct Target {
    path: PathBuf,
    mode: Option<u32>,
}

fn resolve(file: &Path, home: &Path) -> Result<Target, ShellFileError> {
    let metadata = match fs::symlink_metadata(file) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let existing = file
                .ancestors()
                .skip(1)
                .find(|ancestor| ancestor.exists())
                .unwrap_or(Path::new("/"));
            access(existing, AccessFlags::W_OK | AccessFlags::X_OK)
                .map_err(|errno| io_error(existing)(errno.into()))?;
            return Ok(Target {
                path: file.to_owned(),
                mode: None,
            });
        }
        Err(error) => return Err(io_error(file)(error)),
    };
    let path = if metadata.file_type().is_symlink() {
        let target = fs::canonicalize(file).map_err(io_error(file))?;
        let home = fs::canonicalize(home).unwrap_or_else(|_| home.to_owned());
        if !target.starts_with(&home) {
            return Err(ShellFileError::LinksOutsideHome {
                path: file.to_owned(),
                target,
            });
        }
        target
    } else {
        file.to_owned()
    };
    let metadata = fs::metadata(&path).map_err(io_error(&path))?;
    if !metadata.is_file() {
        return Err(ShellFileError::NotAFile { path });
    }
    if metadata.uid() != geteuid().as_raw() {
        return Err(ShellFileError::NotOwned { path });
    }
    if metadata.len() > MAX_FILE_SIZE {
        return Err(ShellFileError::TooLarge { path });
    }
    if metadata.nlink() > 1 {
        return Err(ShellFileError::HardLinked { path });
    }
    access(&path, AccessFlags::W_OK).map_err(|errno| io_error(&path)(errno.into()))?;
    Ok(Target {
        mode: Some(metadata.mode() & 0o7777),
        path,
    })
}

fn read_limited(path: &Path) -> io::Result<Vec<u8>> {
    let mut contents = Vec::new();
    fs::File::open(path)?
        .take(MAX_FILE_SIZE + 1)
        .read_to_end(&mut contents)?;
    if contents.len() as u64 > MAX_FILE_SIZE {
        return Err(io::Error::other("the file is larger than 1 MiB"));
    }
    Ok(contents)
}

/// Replaces `path` through a rename, so a crash never leaves a half-written startup file.
fn write_atomically(path: &Path, contents: &[u8], mode: u32) -> io::Result<()> {
    let temporary = sibling(path, "edit");
    remove_if_present(&temporary)?;
    let written = (|| {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&temporary)?;
        file.write_all(contents)?;
        file.sync_all()?;
        // The mode passed to open is narrowed by the umask.
        fs::set_permissions(&temporary, Permissions::from_mode(mode))?;
        fs::rename(&temporary, path)
    })();
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

fn io_error(path: &Path) -> impl Fn(io::Error) -> ShellFileError + '_ {
    move |source| ShellFileError::Io {
        path: path.to_owned(),
        source,
    }
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::symlink;

    use super::*;
    use crate::path_block;
    use crate::shortcut::path_block::find_block;

    fn has_path_block(file: &Path, block: &str) -> bool {
        read_limited(file).is_ok_and(|contents| find_block(&contents, block).is_some())
    }

    #[test]
    fn edits_files_in_place_keeping_their_mode() {
        let home = tempfile::TempDir::new().unwrap();
        let file = home.path().join(".zshrc");
        fs::write(&file, "alias ll='ls -l'\n").unwrap();
        fs::set_permissions(&file, Permissions::from_mode(0o600)).unwrap();
        let block = path_block(ShellKind::Zsh, &home.path().join(".local/bin"), home.path());

        assert!(!add_path_block(&file, &block, home.path()).unwrap());
        assert!(has_path_block(&file, &block));
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o600);
        assert!(remove_path_block(&file, &block, home.path(), false).unwrap());
        assert_eq!(fs::read(&file).unwrap(), b"alias ll='ls -l'\n");
        assert!(!remove_path_block(&file, &block, home.path(), false).unwrap());
    }

    #[test]
    fn creates_missing_files_and_deletes_them_again() {
        let home = tempfile::TempDir::new().unwrap();
        let file = startup_file(ShellKind::Fish, home.path(), None);
        assert!(file.ends_with(".config/fish/conf.d/claude-manager.fish"));
        let block = path_block(ShellKind::Fish, &home.path().join("bin"), home.path());
        check_shell_file(&file, home.path()).unwrap();
        assert!(add_path_block(&file, &block, home.path()).unwrap());
        assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o644);
        assert!(remove_path_block(&file, &block, home.path(), true).unwrap());
        assert!(!file.exists());
    }

    #[test]
    fn follows_links_only_within_the_home_folder() {
        let home = tempfile::TempDir::new().unwrap();
        let elsewhere = tempfile::TempDir::new().unwrap();
        let dotfiles = home.path().join("dotfiles");
        fs::create_dir(&dotfiles).unwrap();
        fs::write(dotfiles.join("zshrc"), "export A=1\n").unwrap();
        let inside = home.path().join(".zshrc");
        symlink(dotfiles.join("zshrc"), &inside).unwrap();
        let block = path_block(ShellKind::Zsh, &home.path().join("bin"), home.path());
        add_path_block(&inside, &block, home.path()).unwrap();
        assert!(
            fs::symlink_metadata(&inside)
                .unwrap()
                .file_type()
                .is_symlink()
        );
        assert!(has_path_block(&dotfiles.join("zshrc"), &block));

        let outside_target = elsewhere.path().join("zshrc");
        fs::write(&outside_target, "x\n").unwrap();
        let outside = home.path().join(".zprofile");
        symlink(&outside_target, &outside).unwrap();
        assert!(matches!(
            check_shell_file(&outside, home.path()),
            Err(ShellFileError::LinksOutsideHome { .. })
        ));
        assert!(add_path_block(&outside, &block, home.path()).is_err());
        assert_eq!(fs::read(&outside_target).unwrap(), b"x\n");

        let folder = home.path().join(".bashrc");
        fs::create_dir(&folder).unwrap();
        assert!(matches!(
            check_shell_file(&folder, home.path()),
            Err(ShellFileError::NotAFile { .. })
        ));

        let shared = home.path().join(".profile");
        fs::write(&shared, "x\n").unwrap();
        fs::hard_link(&shared, home.path().join("dotfiles/profile")).unwrap();
        assert!(matches!(
            check_shell_file(&shared, home.path()),
            Err(ShellFileError::HardLinked { .. })
        ));
    }

    #[test]
    fn bash_gets_the_login_file_it_reads() {
        let home = tempfile::TempDir::new().unwrap();
        assert_eq!(
            startup_file(ShellKind::Bash, home.path(), None),
            home.path().join(".bash_profile")
        );
        fs::write(home.path().join(".profile"), "").unwrap();
        assert_eq!(
            startup_file(ShellKind::Bash, home.path(), None),
            home.path().join(".profile")
        );
        fs::write(home.path().join(".bash_login"), "").unwrap();
        assert_eq!(
            startup_file(ShellKind::Bash, home.path(), None),
            home.path().join(".bash_login")
        );
        assert_eq!(
            startup_file(ShellKind::Zsh, home.path(), Some(Path::new("/z"))),
            Path::new("/z/.zshrc")
        );
    }
}
