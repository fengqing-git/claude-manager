#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};

use super::error::{Result, require};
use super::files;

const CONVERSIONS: &str = "bc";

pub(super) struct Workspace {
    inner: Option<tempfile::TempDir>,
    path: PathBuf,
    identity: files::Identity,
    _parent: PrivateRoot,
}

impl Workspace {
    pub(super) fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for Workspace {
    fn drop(&mut self) {
        if let Some(inner) = self.inner.take() {
            if files::directory_identity(&self.path).ok().as_ref() == Some(&self.identity) {
                drop(inner);
            } else {
                let _ = inner.keep();
            }
        }
    }
}

struct PrivateRoot {
    handle: Option<File>,
    path: PathBuf,
    identity: files::Identity,
    _ancestors: Vec<File>,
}

impl Drop for PrivateRoot {
    fn drop(&mut self) {
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_DISPOSITION_INFO, FileDispositionInfo, SetFileInformationByHandle,
        };
        drop(self.handle.take());
        let Ok(handle) = open_directory(&self.path, true) else {
            return;
        };
        if files::identity(&handle).ok().as_ref() != Some(&self.identity) {
            return;
        }
        let disposition = FILE_DISPOSITION_INFO { DeleteFile: true };
        // SAFETY: The live handle has DELETE access; nonempty directories are refused.
        unsafe {
            SetFileInformationByHandle(
                handle.as_raw_handle(),
                FileDispositionInfo,
                (&disposition as *const FILE_DISPOSITION_INFO).cast(),
                std::mem::size_of::<FILE_DISPOSITION_INFO>() as u32,
            );
        }
    }
}

/// Chromium cannot open a path over 260 characters, so a browser conversion must sit no deeper
/// than the account's own `<data>\\instances\\<id>\\browser`, whose files it could already open.
pub(super) fn conversion_folder(data: &Path) -> Result<tempfile::TempDir> {
    let root = data.join(CONVERSIONS);
    files::make_directory(&root)?;
    let folder = tempfile::Builder::new()
        .prefix("")
        .rand_bytes(4)
        .tempdir_in(&root)?;
    cm_platform::create_private_dir(folder.path())?;
    cm_platform::check_private_directory(folder.path())?;
    Ok(folder)
}

/// Nothing here outlives a crash: an import moves its copy back before its journal exists.
pub(super) fn discard_conversions(data: &Path) {
    let root = data.join(CONVERSIONS);
    if let Err(error) = std::fs::remove_dir_all(&root)
        && error.kind() != std::io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "an interrupted browser conversion could not be removed");
    }
}

pub(super) fn create(archive: &Path, fallback: &Path) -> Result<Workspace> {
    let destination = archive.parent().ok_or(super::error::ArchiveError::Invalid(
        "missing archive parent",
    ))?;
    let rules =
        cm_platform::FolderRules::new(cm_platform::user_home_dir()?, std::iter::empty::<PathBuf>());
    let shareable = destination
        .to_str()
        .is_some_and(|path| rules.check(path).is_ok());
    let parent = if fixed_local_drive(destination) && !shareable {
        destination
    } else {
        require(
            fixed_local_drive(fallback),
            "no local export workspace volume",
        )?;
        files::make_directory(fallback)?;
        fallback
    };
    let mut paths: Vec<_> = parent
        .ancestors()
        .filter(|path| path.is_absolute())
        .collect();
    paths.reverse();
    let ancestors = paths
        .into_iter()
        .map(|path| open_directory(path, false))
        .collect::<Result<Vec<_>>>()?;
    let path = parent.join(format!(".cm-export-{}", uuid::Uuid::new_v4()));
    cm_platform::create_private_dir_new(&path)?;
    let handle = open_directory(&path, false)?;
    cm_platform::check_private_file(&handle)?;
    let guard = PrivateRoot {
        identity: files::identity(&handle)?,
        handle: Some(handle),
        path: path.clone(),
        _ancestors: ancestors,
    };
    let inner = tempfile::Builder::new()
        .prefix("export-")
        .tempdir_in(&path)?;
    cm_platform::create_private_dir(inner.path())?;
    cm_platform::check_private_directory(inner.path())?;
    let path = inner.path().to_owned();
    let identity = files::directory_identity(&path)?;
    Ok(Workspace {
        inner: Some(inner),
        path,
        identity,
        _parent: guard,
    })
}

fn fixed_local_drive(path: &Path) -> bool {
    let path = cm_platform::without_verbatim_prefix(path);
    let Some(path) = path.to_str() else {
        return false;
    };
    let bytes = path.as_bytes();
    if !matches!(bytes, [drive, b':', b'\\', ..] if drive.is_ascii_alphabetic()) {
        return false;
    }
    let root = [u16::from(bytes[0]), u16::from(b':'), u16::from(b'\\'), 0];
    // SAFETY: The NUL-terminated drive root lives through this call; 3 is DRIVE_FIXED.
    unsafe { windows_sys::Win32::Storage::FileSystem::GetDriveTypeW(root.as_ptr()) == 3 }
}

fn open_directory(path: &Path, delete: bool) -> Result<File> {
    let file = OpenOptions::new()
        .access_mode(0x0002_0000 | 0x80 | if delete { 0x0001_0000 } else { 0 })
        .share_mode(3)
        .custom_flags(0x00200000 | 0x02000000)
        .open(path)?;
    let metadata = file.metadata()?;
    require(
        metadata.is_dir() && metadata.file_attributes() & 0x400 == 0,
        "unsafe archive parent",
    )?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversion_sits_no_deeper_than_the_account_profile() {
        let data = tempfile::tempdir().unwrap();
        let id = uuid::Uuid::nil().to_string();
        let account = data.path().join("instances").join(&id).join("browser");
        let folder = conversion_folder(data.path()).unwrap();
        let copy = folder.path().join(&id).join("browser");
        assert!(copy.as_os_str().len() <= account.as_os_str().len());
        cm_platform::check_private_directory(folder.path()).unwrap();
    }

    #[test]
    fn interrupted_conversions_are_discarded() {
        let data = tempfile::tempdir().unwrap();
        discard_conversions(data.path());
        let folder = conversion_folder(data.path()).unwrap().keep();
        std::fs::write(folder.join("left-behind"), b"copy").unwrap();
        discard_conversions(data.path());
        assert!(!data.path().join(CONVERSIONS).exists());
    }

    #[test]
    fn workspace_uses_destination_volume_and_removes_only_its_own_directories() {
        let parent = tempfile::tempdir().unwrap();
        let fallback = parent.path().join("fallback");
        let existing = parent.path().join("existing-file");
        std::fs::write(&existing, b"keep").unwrap();
        let workspace = create(&parent.path().join("archive.cmaccount"), &fallback).unwrap();
        let private_root = workspace.path().parent().unwrap().to_owned();
        assert_eq!(private_root.parent(), Some(parent.path()));
        cm_platform::check_private_directory(&private_root).unwrap();
        cm_platform::check_private_directory(workspace.path()).unwrap();
        let shared_pin = OpenOptions::new()
            .access_mode(1 | 0x80)
            .share_mode(3)
            .custom_flags(0x00200000 | 0x02000000)
            .open(&private_root)
            .unwrap();
        assert!(std::fs::rename(&private_root, parent.path().join("moved")).is_err());
        assert!(std::fs::rename(parent.path(), parent.path().with_extension("moved")).is_err());
        drop(shared_pin);
        std::fs::write(workspace.path().join("owned-temporary"), b"temporary").unwrap();
        drop(workspace);
        assert!(!private_root.exists());
        assert_eq!(std::fs::read(existing).unwrap(), b"keep");
    }

    #[test]
    fn network_archive_keeps_unencrypted_staging_on_the_local_volume() {
        let parent = tempfile::tempdir().unwrap();
        cm_platform::create_private_dir(parent.path()).unwrap();
        cm_platform::check_private_directory(parent.path()).unwrap();
        let fallback = parent.path().join("fallback");
        let workspace = create(Path::new(r"\\server\share\archive.cmaccount"), &fallback).unwrap();
        assert_eq!(
            workspace.path().parent().unwrap().parent(),
            Some(fallback.as_path())
        );
        assert!(!fixed_local_drive(Path::new(r"\\server\share")));
    }

    #[test]
    fn private_root_cleanup_preserves_a_replaced_directory() {
        let parent = tempfile::tempdir().unwrap();
        let path = parent.path().join("private");
        cm_platform::create_private_dir_new(&path).unwrap();
        let handle = open_directory(&path, false).unwrap();
        let mut root = PrivateRoot {
            identity: files::identity(&handle).unwrap(),
            handle: Some(handle),
            path: path.clone(),
            _ancestors: vec![open_directory(parent.path(), false).unwrap()],
        };
        drop(root.handle.take());
        std::fs::rename(&path, parent.path().join("original")).unwrap();
        cm_platform::create_private_dir_new(&path).unwrap();
        drop(root);
        assert!(path.is_dir());
        assert!(parent.path().join("original").is_dir());
    }
}
