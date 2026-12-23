//! Windows's part: a fixed disk that keeps permissions and sparse files, and on it a folder that
//! only this person, administrators and Windows itself can change or replace.
#![allow(unsafe_code)]

use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::mem::size_of;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::ptr::null_mut;

use windows_sys::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_CANT_RESOLVE_FILENAME, ERROR_DEV_NOT_EXIST,
    ERROR_DEVICE_NOT_CONNECTED, ERROR_DIRECTORY, ERROR_FILE_INVALID, ERROR_FILE_NOT_FOUND,
    ERROR_FILENAME_EXCED_RANGE, ERROR_INVALID_DRIVE, ERROR_INVALID_NAME, ERROR_NO_SUCH_DEVICE,
    ERROR_NOT_READY, ERROR_PATH_NOT_FOUND, ERROR_UNRECOGNIZED_VOLUME, ERROR_WRITE_PROTECT,
    FVE_E_LOCKED_VOLUME,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ADD_SUBDIRECTORY, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_ENCRYPTED,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_TAG_INFO, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_READ, FILE_SHARE_DELETE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, FileAttributeTagInfo, GetDiskFreeSpaceExW, GetDriveTypeW,
    GetFileInformationByHandleEx, GetFinalPathNameByHandleW, GetVolumeInformationW,
    QueryDosDeviceW, VOLUME_NAME_DOS, VOLUME_NAME_GUID,
};

use super::windows_access::access_list;
use super::windows_path::{self, drive_path};
use super::windows_rules::{are_letters_hidden, is_safe, is_volume_root, judge};
use super::{DiskFolderRefusal, cloud, not_writable};
use crate::private_access::make_private;
use crate::windows::code_page::read_in_code_page;
use crate::windows::security::{current_sid, wide};

pub(super) use super::windows_access::check_owner;
pub(super) use super::windows_notices::{is_open_to_others, notices};
pub(super) use super::windows_rules::Drive;

/// What Windows says of everything on a drive whose BitLocker key it has not been given.
const LOCKED: u32 = FVE_E_LOCKED_VOLUME as u32;

/// Asks what a drive is, given its root such as `D:\`; tests put another answer in its place.
pub(super) type Volumes<'a> = &'a dyn Fn(&str) -> io::Result<Drive>;

/// A chosen folder on a disk that can hold accounts' disks.
pub(super) struct Folder {
    /// As Windows spells it, without `\\?\`.
    pub path: PathBuf,
    pub disk: Disk,
    /// The folder and all above it. While they are open like this, none can be renamed, removed
    /// or replaced.
    _held: Vec<File>,
}

/// The disk a folder is on.
pub(super) struct Disk {
    pub mount_point: PathBuf,
    pub file_system: String,
    pub available_bytes: u64,
}

/// The disk of this computer that `folder` is on, which is not opened.
pub(super) fn disk(folder: &Path) -> io::Result<Disk> {
    let path = folder.to_str().and_then(|path| drive_path(path).ok());
    let path = path.ok_or(io::ErrorKind::InvalidInput)?;
    let root = &path[..3];
    let drive = volume(root)?;
    if drive.is_hidden {
        return Err(system_error(ERROR_ACCESS_DENIED));
    }
    if drive.device.is_empty() {
        return Err(io::ErrorKind::NotFound.into());
    }
    // Looking for the folder could reach another computer.
    if !drive.is_volume() {
        return Err(io::ErrorKind::Unsupported.into());
    }
    fs::symlink_metadata(folder)?;
    Ok(Disk {
        mount_point: root.into(),
        file_system: drive.file_system,
        available_bytes: drive.available_bytes,
    })
}

pub(super) fn volume(root: &str) -> io::Result<Drive> {
    let name = wide(OsStr::new(root))?;
    let device = match dos_device(&root[..2]) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => String::new(),
        Err(error) if are_letters_hidden(&error, || dos_device(&crate::system_drive()?)) => {
            return Ok(Drive {
                is_hidden: true,
                ..Drive::default()
            });
        }
        device => device?,
    };
    let mut drive = Drive {
        device,
        // SAFETY: the root's name is terminated and outlives the call.
        kind: unsafe { GetDriveTypeW(name.as_ptr()) },
        ..Drive::default()
    };
    if !drive.is_volume() {
        return Ok(drive);
    }
    let mut file_system = [0u16; 64];
    // SAFETY: the root's name is terminated, and the two outputs asked for are writable for the
    // lengths given.
    if unsafe {
        GetVolumeInformationW(
            name.as_ptr(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut drive.flags,
            file_system.as_mut_ptr(),
            file_system.len() as u32,
        )
    } == 0
    {
        let error = io::Error::last_os_error();
        if error.raw_os_error() == Some(ERROR_UNRECOGNIZED_VOLUME as i32) {
            // What Windows calls a disk that is not formatted, or not for Windows.
            drive.file_system = "RAW".to_owned();
            return Ok(drive);
        }
        return Err(error);
    }
    drive.file_system = until_nul(&file_system);
    // SAFETY: the root's name is terminated and the one output asked for is writable.
    if unsafe {
        GetDiskFreeSpaceExW(
            name.as_ptr(),
            &mut drive.available_bytes,
            null_mut(),
            null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(drive)
}

/// What a drive letter such as `D:` stands for.
fn dos_device(letter: &str) -> io::Result<String> {
    let name = wide(OsStr::new(letter))?;
    let mut target = vec![0u16; 32768];
    // SAFETY: the name is terminated and the output is writable for the length given.
    if unsafe { QueryDosDeviceW(name.as_ptr(), target.as_mut_ptr(), target.len() as u32) } == 0 {
        return Err(io::Error::last_os_error());
    }
    // What the letter stood for before follows after the first NUL.
    Ok(until_nul(&target))
}

fn until_nul(text: &[u16]) -> String {
    let end = text
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(text.len());
    String::from_utf16_lossy(&text[..end])
}

pub(super) fn open(chosen: &Path, volumes: Volumes<'_>) -> Result<Folder, DiskFolderRefusal> {
    let unusable = || DiskFolderRefusal::UnusableName {
        path: chosen.to_owned(),
    };
    let refuse = |error| refused(chosen, error);
    let path = drive_path(chosen.to_str().ok_or_else(unusable)?)?;
    let (root, names) = path.split_at(3);
    let mount_point = PathBuf::from(root);
    let drive = volumes(root).map_err(|error| refused(&mount_point, error))?;
    judge(root, &drive)?;

    let me = current_sid().map_err(refuse)?;
    let mut at = mount_point.clone();
    let mut folder = open_above(&at, &me, true)?;
    match final_path(&folder, VOLUME_NAME_GUID) {
        Ok(path) if is_volume_root(&path) => {}
        Ok(_) => return Err(DiskFolderRefusal::DriveAlias { path: mount_point }),
        Err(error) => {
            // Some programs make drives of which Windows knows no volume.
            tracing::warn!(%error, "a drive has no volume of its own");
            return Err(DiskFolderRefusal::UnsupportedDrive { path: mount_point });
        }
    }
    let mut held = Vec::new();
    for name in names.split('\\').filter(|name| !name.is_empty()) {
        at.push(name);
        held.push(std::mem::replace(&mut folder, open_above(&at, &me, false)?));
    }
    // Short names such as `PROGRA~1` are long ones here.
    let path = drive_path(&final_path(&folder, VOLUME_NAME_DOS).map_err(refuse)?)?;
    if path[..3] != *root {
        return Err(DiskFolderRefusal::DriveAlias { path: mount_point });
    }
    let path = PathBuf::from(path);
    check_attributes(&path, &folder)?;
    cloud::check(&path)?;
    held.push(folder);
    Ok(Folder {
        path,
        disk: Disk {
            mount_point,
            file_system: drive.file_system,
            available_bytes: drive.available_bytes,
        },
        _held: held,
    })
}

/// Opens a folder above a location, unless it is a link or others can change it.
fn open_above(path: &Path, me: &str, is_drive_root: bool) -> Result<File, DiskFolderRefusal> {
    let refuse = |error| refused(path, error);
    let folder = open_itself(path).map_err(refuse)?;
    let (owner, entries) = access_list(&folder).map_err(refuse)?;
    if is_safe(&owner, entries.as_deref(), me, is_drive_root) {
        return Ok(folder);
    }
    let path = path.to_owned();
    Err(if is_drive_root {
        DiskFolderRefusal::UnsafeDrive { path }
    } else {
        DiskFolderRefusal::UnsafeParent { path }
    })
}

/// Opens the folder at `path`, unless a link is anywhere along it.
pub(super) fn open_folder(path: &Path) -> io::Result<File> {
    let folder = open_itself(path)?;
    let opened = final_path(&folder, VOLUME_NAME_DOS)?;
    let plain = |path: &str| drive_path(path).ok().map(|path| path.to_lowercase());
    // A link further up, or a letter that stands for a folder, leads somewhere else.
    if path
        .to_str()
        .and_then(plain)
        .is_some_and(|path| plain(&opened) == Some(path))
    {
        Ok(folder)
    } else {
        Err(system_error(ERROR_CANT_RESOLVE_FILENAME))
    }
}

/// Opens the folder at `path`, which may not be a link itself, so that it stays where it is.
fn open_itself(path: &Path) -> io::Result<File> {
    let folder = OpenOptions::new()
        .access_mode(FILE_GENERIC_READ)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let attributes = attributes(&folder)?;
    if attributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return Err(system_error(ERROR_CANT_RESOLVE_FILENAME));
    }
    if attributes & FILE_ATTRIBUTE_DIRECTORY == 0 {
        return Err(system_error(ERROR_DIRECTORY));
    }
    Ok(folder)
}

fn system_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(code as i32)
}

fn attributes(file: &File) -> io::Result<u32> {
    let mut found = FILE_ATTRIBUTE_TAG_INFO::default();
    // SAFETY: the handle is live and the output is one writable record of the size given.
    if unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FileAttributeTagInfo,
            (&raw mut found).cast(),
            size_of::<FILE_ATTRIBUTE_TAG_INFO>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(found.FileAttributes)
}

/// The path of an open folder as Windows spells it, which starts with `\\?\`.
fn final_path(folder: &File, form: u32) -> io::Result<String> {
    let mut path = vec![0u16; 32768];
    // SAFETY: the handle is live and the output is writable for the length given.
    let length = unsafe {
        GetFinalPathNameByHandleW(
            folder.as_raw_handle(),
            path.as_mut_ptr(),
            path.len() as u32,
            form,
        )
    } as usize;
    if length == 0 {
        return Err(io::Error::last_os_error());
    }
    let path = path
        .get(..length)
        .ok_or_else(|| system_error(ERROR_FILENAME_EXCED_RANGE))?;
    String::from_utf16(path).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

/// Refuses a folder that hands down EFS encryption to what is made in it.
pub(super) fn check_attributes(path: &Path, folder: &File) -> Result<(), DiskFolderRefusal> {
    let attributes = attributes(folder).map_err(|error| refused(path, error))?;
    if attributes & FILE_ATTRIBUTE_ENCRYPTED == 0 {
        Ok(())
    } else {
        Err(DiskFolderRefusal::EfsEncrypted {
            path: path.to_owned(),
        })
    }
}

/// Refuses a location that some program would not find by its path.
pub(super) fn check_path(root: &Path) -> Result<(), DiskFolderRefusal> {
    let path = root.to_owned();
    let Some(text) = root.to_str().filter(|text| windows_path::fits(text)) else {
        return Err(DiskFolderRefusal::PathTooLong { path });
    };
    let read = read_in_code_page(text).map_err(|error| refused(root, error))?;
    if read == text {
        Ok(())
    } else {
        Err(DiskFolderRefusal::UnsupportedCharacters { path })
    }
}

/// Whether a folder can be made in `folder`.
pub(super) fn check_writable(folder: &Path) -> Result<(), DiskFolderRefusal> {
    OpenOptions::new()
        .access_mode(FILE_ADD_SUBDIRECTORY)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
        .open(folder)
        .map(drop)
        .map_err(|error| not_writable(refused(folder, error)))
}

pub(super) fn refused(path: &Path, error: io::Error) -> DiskFolderRefusal {
    let path = path.to_owned();
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND) => DiskFolderRefusal::Missing { path },
        Some(
            ERROR_INVALID_DRIVE
            | ERROR_NOT_READY
            | ERROR_DEV_NOT_EXIST
            | ERROR_NO_SUCH_DEVICE
            | ERROR_FILE_INVALID
            | ERROR_DEVICE_NOT_CONNECTED,
        ) => DiskFolderRefusal::DiskMissing { path },
        Some(LOCKED) => DiskFolderRefusal::Locked { path },
        Some(ERROR_DIRECTORY) => DiskFolderRefusal::NotAFolder { path },
        Some(ERROR_CANT_RESOLVE_FILENAME) => DiskFolderRefusal::Link { path },
        Some(ERROR_INVALID_NAME) => DiskFolderRefusal::UnusableName { path },
        Some(ERROR_FILENAME_EXCED_RANGE) => DiskFolderRefusal::PathTooLong { path },
        Some(ERROR_WRITE_PROTECT) => DiskFolderRefusal::ReadOnly { path },
        Some(ERROR_ACCESS_DENIED) => DiskFolderRefusal::NoPermission {
            path,
            source: error,
        },
        _ => DiskFolderRefusal::Unreadable {
            path,
            source: error,
        },
    }
}

/// Closes a location to everyone but its owner.
pub(super) fn protect(root: &Path) -> io::Result<()> {
    let opened = open_folder(root)?;
    let folder = crate::windows::owner::open_to_protect(
        OpenOptions::new()
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT),
        root,
    )?;
    if crate::file_identity(&opened)? != crate::file_identity(&folder)? {
        return Err(system_error(ERROR_CANT_RESOLVE_FILENAME));
    }
    make_private(&folder, &current_sid()?)
}

/// The folder of this program, and the one Claude Manager is installed in.
pub(super) fn program_folders() -> Vec<PathBuf> {
    let program = std::env::current_exe().ok();
    program
        .as_deref()
        .and_then(Path::parent)
        .map(Path::to_owned)
        .into_iter()
        .chain(crate::installed_app_dir())
        .collect()
}
