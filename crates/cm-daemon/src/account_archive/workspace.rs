//! The private folder one export works in. A copy of the account's disk and the new one made
//! from it go there, neither of them encrypted: up to twice the room that disk takes, until the
//! export is over.
#![allow(unsafe_code)]

#[cfg(windows)]
use std::fs::{File, OpenOptions};
use std::io;
#[cfg(windows)]
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
#[cfg(windows)]
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use cm_instance::{DiskLocation, InstanceDir};
use uuid::Uuid;

use super::error::Result;
#[cfg(windows)]
use super::error::{ArchiveError, require};
use super::files;
use super::leftovers::{self, Note};
use crate::errors::Chain;

/// How long another disk may take to say how full it is. One that sleeps answers sooner.
const ANSWER_LIMIT: Duration = Duration::from_secs(20);
#[cfg(windows)]
const CONVERSIONS: &str = "bc";

/// Goes with everything in it when dropped, which blocks.
pub(super) struct Workspace {
    inner: Option<tempfile::TempDir>,
    path: PathBuf,
    identity: files::Identity,
    _root: PrivateRoot,
    /// Last: it goes only once the folder is gone.
    _note: Option<Note>,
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

/// The folder around the one an export works in, for this user alone.
struct PrivateRoot {
    path: PathBuf,
    identity: files::Identity,
    /// Nothing takes the place of the folder, or of one around it, while these are open.
    #[cfg(windows)]
    handle: Option<File>,
    #[cfg(windows)]
    _ancestors: Vec<File>,
}

impl PrivateRoot {
    /// Makes `path`, but nothing around it.
    #[cfg(windows)]
    fn create(path: &Path) -> Result<Self> {
        let mut paths: Vec<_> = path
            .ancestors()
            .skip(1)
            .filter(|path| path.is_absolute())
            .collect();
        paths.reverse();
        let ancestors = paths
            .into_iter()
            .map(|path| open_directory(path, false))
            .collect::<Result<Vec<_>>>()?;
        create_new(path)?;
        let handle = open_directory(path, false)?;
        cm_platform::check_private_file(&handle)?;
        Ok(Self {
            identity: files::identity(&handle)?,
            handle: Some(handle),
            path: path.to_owned(),
            _ancestors: ancestors,
        })
    }

    /// Makes `path`, but nothing around it.
    #[cfg(not(windows))]
    fn create(path: &Path) -> Result<Self> {
        create_new(path)?;
        cm_platform::check_private_directory(path)?;
        Ok(Self {
            identity: files::directory_identity(path)?,
            path: path.to_owned(),
        })
    }
}

#[cfg(windows)]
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

#[cfg(not(windows))]
impl Drop for PrivateRoot {
    fn drop(&mut self) {
        if files::directory_identity(&self.path).ok().as_ref() == Some(&self.identity) {
            // One that is not empty stays.
            let _ = std::fs::remove_dir(&self.path);
        }
    }
}

/// Nothing here outlives a crash: an import moves its copy back before its journal exists.
#[cfg(windows)]
pub(super) fn discard_conversions(data: &Path) {
    let root = data.join(CONVERSIONS);
    if let Err(error) = std::fs::remove_dir_all(&root)
        && error.kind() != io::ErrorKind::NotFound
    {
        tracing::warn!(%error, "an interrupted browser conversion could not be removed");
    }
}

/// Where an export makes its folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Parent<'a> {
    /// Beside the copy it saves.
    Destination(&'a Path),
    /// Beside the account's own disk, on another disk.
    Place(&'a DiskLocation),
    /// In the data folder, on the computer's own disk.
    Data,
}

/// An account's disk may be on another one because the computer's own has too little room, so an
/// export works there too if it can. If it cannot, the computer's own may have the room, and is
/// the one that people are told is full otherwise.
fn choose<'a>(
    destination: Option<&'a Path>,
    place: Option<&'a DiskLocation>,
    has_room: impl FnOnce(&DiskLocation) -> bool,
) -> Parent<'a> {
    if let Some(folder) = destination {
        return Parent::Destination(folder);
    }
    match place.filter(|place| has_room(place)) {
        Some(place) => Parent::Place(place),
        None => Parent::Data,
    }
}

/// Blocks. The folder for an export of `account` to `archive`. Fails when the disk with the
/// account's Linux is away.
pub(super) fn create(archive: &Path, account: &InstanceDir, staging: &Path) -> Result<Workspace> {
    create_with(archive, account, staging, |place| {
        has_room(place, account.disk(), ANSWER_LIMIT, |folder| {
            cm_platform::volume_info(folder).map(|volume| volume.available_bytes)
        })
    })
}

fn create_with(
    archive: &Path,
    account: &InstanceDir,
    staging: &Path,
    has_room: impl FnOnce(&DiskLocation) -> bool,
) -> Result<Workspace> {
    let place = account.location();
    if let Some(place) = place {
        place.check().map_err(io::Error::other)?;
    }
    let parent = choose(destination(archive)?, place, has_room);
    create_in(parent, staging).or_else(|error| {
        if !matches!(parent, Parent::Place(_)) {
            return Err(error);
        }
        // A disk that is failing may still be read, and an export is what saves the account then.
        tracing::warn!(error = %Chain(&error), "an export cannot work on the account's disk, so it works in the data folder");
        create_in(Parent::Data, staging)
    })
}

/// Whether an export of the Linux disk at `disk` has the room it needs in `place`, by what `free`
/// says of that folder. Without an answer within `limit` it has not.
fn has_room(
    place: &DiskLocation,
    disk: PathBuf,
    limit: Duration,
    free: impl FnOnce(&Path) -> io::Result<u64> + Send + 'static,
) -> bool {
    let folder = place.root.clone();
    let measured = within(limit, move || {
        let needed = cm_instance::export_space_needed(&disk, &folder).map_err(io::Error::other)?;
        Ok((needed, free(&folder)?))
    });
    match measured {
        Ok((needed, available)) if needed <= available => true,
        Ok((needed, available)) => {
            tracing::info!(
                needed,
                available,
                "the account's disk lacks the room for its export, which works in the data folder"
            );
            false
        }
        Err(error) => {
            tracing::warn!(error = %Chain(&error), "the account's disk does not say how full it is; its export works in the data folder");
            false
        }
    }
}

/// What `look` answers within `limit`. A disk that never answers keeps the thread made for it: one
/// of tokio's would keep the daemon from ending.
fn within<T: Send + 'static>(
    limit: Duration,
    look: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    let (sender, answer) = mpsc::channel();
    thread::Builder::new()
        .name("export-room".to_owned())
        .spawn(move || {
            let _ = sender.send(look());
        })?;
    answer
        .recv_timeout(limit)
        .unwrap_or_else(|_| Err(io::ErrorKind::TimedOut.into()))
}

fn create_in(parent: Parent<'_>, staging: &Path) -> Result<Workspace> {
    #[cfg(windows)]
    require(
        parent != Parent::Data || fixed_local_drive(staging),
        "no local export workspace volume",
    )?;
    files::make_directory(staging)?;
    let export = Uuid::new_v4();
    let (parent, note) = match parent {
        Parent::Destination(folder) => {
            let note = Note::write(staging, export, folder, None)?;
            (folder, Some(note))
        }
        Parent::Place(place) => {
            let note = Note::write(staging, export, &place.root, Some(place.id))?;
            (place.root.as_path(), Some(note))
        }
        Parent::Data => (staging, None),
    };
    let root = PrivateRoot::create(&parent.join(leftovers::folder_name(export)))?;
    let inner = tempfile::Builder::new()
        .prefix("export-")
        .tempdir_in(&root.path)?;
    cm_platform::create_private_dir(inner.path())?;
    cm_platform::check_private_directory(inner.path())?;
    let path = inner.path().to_owned();
    let identity = files::directory_identity(&path)?;
    Ok(Workspace {
        inner: Some(inner),
        path,
        identity,
        _root: root,
        _note: note,
    })
}

/// As it is, so that a full disk is still told apart.
fn create_new(path: &Path) -> Result<()> {
    cm_platform::create_private_dir_new(path).map_err(|error| match error {
        cm_platform::PathsError::Create { source, .. } => source.into(),
        other => other.into(),
    })
}

/// The folder `archive` goes in, if it is on one of the computer's own drives and no Linux can be
/// let see it.
#[cfg(windows)]
fn destination(archive: &Path) -> Result<Option<&Path>> {
    let folder = archive
        .parent()
        .ok_or(ArchiveError::Invalid("missing archive parent"))?;
    let rules =
        cm_platform::FolderRules::new(cm_platform::user_home_dir()?, std::iter::empty::<PathBuf>());
    let shareable = folder
        .to_str()
        .is_some_and(|path| rules.check(path).is_ok());
    Ok((fixed_local_drive(folder) && !shareable).then_some(folder))
}

/// Exports never work there on a Mac.
#[cfg(not(windows))]
fn destination(_archive: &Path) -> Result<Option<&Path>> {
    Ok(None)
}

#[cfg(windows)]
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

#[cfg(windows)]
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
#[path = "workspace_tests.rs"]
mod tests;
