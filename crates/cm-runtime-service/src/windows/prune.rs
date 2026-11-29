#![allow(unsafe_code)]

//! The setup program's sweep of the release folders; see [`crate::payload_prune`].

use std::fs::{self, File, Metadata};
use std::io;
use std::os::windows::fs::MetadataExt;
use std::path::Path;
use std::ptr::null;
use std::time::Duration;

use windows_sys::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_READONLY, MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW,
};

use super::{files, install_path, install_root};
use crate::payload_prune::{self, Keep, Pruned, Removal, Remover};

/// A file another program holds open, such as a virus scanner, is tried this often before it is
/// left for the next restart.
const TRIES: u32 = 8;
const PAUSE: Duration = Duration::from_millis(250);

/// Removes from the release folders whatever the installed signed inventory doesn't list. The
/// setup program runs it once the new release's inventory and programs are in place.
pub fn prune_install(root: &Path) -> io::Result<Pruned> {
    let release = verified(root)?;
    let keep = Keep::members(
        release
            .manifest
            .files
            .iter()
            .map(|member| member.path.as_path()),
    );
    payload_prune::prune(&release.root, &keep, &Windows)
}

/// Removes the release folders whole, with whatever else is left in them, for the uninstaller.
pub fn remove_release_folders(root: &Path) -> io::Result<Pruned> {
    let release = verified(root)?;
    payload_prune::prune(&release.root, &Keep::default(), &Windows)
}

/// The installation at `root`, whose folder, signed inventory and control programs are trusted
/// and stay pinned while it lives.
fn verified(root: &Path) -> io::Result<files::InstalledRelease> {
    install_root::require_administrator()?;
    let root = install_path::checked(root)?;
    files::InstalledRelease::load_scoped(&root, false)
}

struct Windows;

impl Remover for Windows {
    type Held = File;

    fn hold(&self, folder: &Path) -> io::Result<File> {
        files::open(folder, true)
    }

    fn remove_file(&self, path: &Path) -> io::Result<Removal> {
        writable(path)?;
        retry(path, || fs::remove_file(path))
    }

    fn remove_folder(&self, path: &Path) -> io::Result<Removal> {
        retry(path, || fs::remove_dir(path))
    }

    fn remove_link(&self, path: &Path, metadata: &Metadata) -> io::Result<Removal> {
        // RemoveDirectoryW and DeleteFileW remove a link or junction, not what it points to.
        if metadata.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
            retry(path, || fs::remove_dir(path))
        } else {
            retry(path, || fs::remove_file(path))
        }
    }

    fn remove_folder_at_restart(&self, path: &Path) -> io::Result<()> {
        at_restart(path)
    }
}

/// Clears the read-only attribute of a plain file, which would stop its removal.
fn writable(path: &Path) -> io::Result<()> {
    let metadata = match fs::symlink_metadata(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        metadata => metadata?,
    };
    if metadata.is_file()
        && !cm_platform::is_reparse(&metadata)
        && metadata.file_attributes() & FILE_ATTRIBUTE_READONLY != 0
    {
        let mut permissions = metadata.permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        permissions.set_readonly(false);
        fs::set_permissions(path, permissions)?;
    }
    Ok(())
}

fn retry(path: &Path, remove: impl Fn() -> io::Result<()>) -> io::Result<Removal> {
    for _ in 0..TRIES {
        match remove() {
            Ok(()) => return Ok(Removal::Now),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Removal::Now),
            Err(error) if in_use(&error) => std::thread::sleep(PAUSE),
            Err(error) => return Err(error),
        }
    }
    at_restart(path)?;
    Ok(Removal::AtRestart)
}

/// Access denied (a running program), sharing or lock violation, or a folder that still lists
/// a file another program is closing.
fn in_use(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(5 | 32 | 33 | 145))
}

fn at_restart(path: &Path) -> io::Result<()> {
    let name = files::wide(path.as_os_str())?;
    // SAFETY: the path is terminated and outlives the call; no new name means "delete".
    if unsafe { MoveFileExW(name.as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn pruned(root: &Path, listed: &[&str]) -> Pruned {
        let paths: Vec<_> = listed.iter().map(Path::new).collect();
        payload_prune::prune(root, &Keep::members(paths), &Windows).unwrap()
    }

    #[test]
    fn a_junction_goes_and_what_it_points_to_stays() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("keep.txt"), b"x").unwrap();
        fs::create_dir_all(root.path().join("browser")).unwrap();
        fs::write(root.path().join("browser/chrome.exe"), b"x").unwrap();
        let link = root.path().join("browser").join("old");
        let status = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(&link)
            .arg(outside.path())
            .status()
            .unwrap();
        assert!(status.success());
        let pruned = pruned(root.path(), &["browser/chrome.exe"]);
        assert_eq!(pruned.removed, ["browser/old"]);
        assert!(!link.exists());
        assert!(outside.path().join("keep.txt").is_file());
    }

    #[test]
    fn read_only_files_go_and_folders_held_open_still_empty() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("browser").join("old");
        fs::create_dir_all(&folder).unwrap();
        let file = folder.join("stale.dll");
        fs::write(&file, b"x").unwrap();
        let mut permissions = fs::metadata(&file).unwrap().permissions();
        permissions.set_readonly(true);
        fs::set_permissions(&file, permissions).unwrap();
        let _parent = files::open(&root.path().join("browser"), true).unwrap();
        let pruned = pruned(root.path(), &["browser/chrome.exe"]);
        assert_eq!(pruned.removed, ["browser/old/stale.dll", "browser/old"]);
        assert!(!folder.exists());
    }

    #[test]
    fn a_file_held_open_goes_at_the_restart() {
        let root = tempfile::tempdir().unwrap();
        fs::create_dir_all(root.path().join("mcp")).unwrap();
        let file = root.path().join("mcp").join("held.js");
        fs::write(&file, b"x").unwrap();
        let held = files::open(&file, false).unwrap();
        match payload_prune::prune(root.path(), &Keep::default(), &Windows) {
            Ok(pruned) => assert_eq!(pruned.at_restart, ["mcp/held.js", "mcp"]),
            // Delaying needs an administrator; an unelevated test sees the refusal instead.
            Err(error) => assert_eq!(error.raw_os_error(), Some(5), "{error}"),
        }
        assert!(file.is_file());
        drop(held);
    }
}
