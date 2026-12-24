//! The steps of deleting on Windows, as the shared folder's file service takes them
//! (`cm-guest-bridge`'s `sftp/platform/windows.rs`): a folder is held open, sharing everything
//! but deleting, so that nothing can move it or put a link in its place while it is gone
//! through; nothing that is a link, a junction or another reparse point is ever gone into, it
//! is removed itself. Paths are written `\\?\…`, so that long ones work and names are taken as
//! they are. Read-only files go too; what a program holds open stays until a later try.
#![allow(unsafe_code)]

use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::os::windows::io::AsRawHandle;
use std::path::{Component, Path, PathBuf, Prefix};

use windows_sys::Win32::Foundation::{
    ERROR_INVALID_FUNCTION, ERROR_INVALID_PARAMETER, ERROR_NOT_SUPPORTED,
};
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_NORMAL, FILE_ATTRIBUTE_READONLY,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_BASIC_INFO, FILE_DISPOSITION_FLAG_DELETE,
    FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE, FILE_DISPOSITION_FLAG_POSIX_SEMANTICS,
    FILE_DISPOSITION_INFO, FILE_DISPOSITION_INFO_EX, FILE_FLAG_BACKUP_SEMANTICS,
    FILE_FLAG_OPEN_REPARSE_POINT, FILE_INFO_BY_HANDLE_CLASS, FILE_LIST_DIRECTORY,
    FILE_READ_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, FileBasicInfo,
    FileDispositionInfo, FileDispositionInfoEx, SetFileInformationByHandle,
};

use super::remove::{self, Entry};

pub(super) struct Folder {
    path: PathBuf,
    file: File,
    /// The folders it is in, held as long as it is.
    _parents: Vec<File>,
}

/// Opens `path` itself, never what a reparse point there names, and keeps anyone else from
/// moving or deleting it while it is open.
fn open(path: &Path, access: u32) -> io::Result<File> {
    OpenOptions::new()
        .access_mode(access)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
}

fn is_plain_folder(file: &File) -> io::Result<bool> {
    let attributes = file.metadata()?.file_attributes();
    Ok(
        attributes & (FILE_ATTRIBUTE_DIRECTORY | FILE_ATTRIBUTE_REPARSE_POINT)
            == FILE_ATTRIBUTE_DIRECTORY,
    )
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, what)
}

impl remove::Folder for Folder {
    type Other = File;
    /// A disk mounted in a folder is a reparse point here, which is never gone into.
    type Disk = ();

    fn open(path: &Path) -> io::Result<Self> {
        let mut parts = path.components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            return Err(invalid("the path has no drive"));
        };
        let (Prefix::Disk(drive) | Prefix::VerbatimDisk(drive)) = prefix.kind() else {
            return Err(invalid("the path is not on a drive of this computer"));
        };
        if parts.next() != Some(Component::RootDir) {
            return Err(invalid("the path is not absolute"));
        }
        let mut path = PathBuf::from(format!(r"\\?\{}:\", char::from(drive)));
        let mut file = open(&path, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)?;
        let mut parents = Vec::new();
        for part in parts {
            let Component::Normal(name) = part else {
                return Err(invalid("the path has . or .."));
            };
            path.push(name);
            let next = open(&path, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES)?;
            if !is_plain_folder(&next)? {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "a folder on the way is a link or a reparse point",
                ));
            }
            parents.push(std::mem::replace(&mut file, next));
        }
        Ok(Self {
            path,
            file,
            _parents: parents,
        })
    }

    fn disk(&self) {}

    fn names(&self) -> io::Result<Vec<OsString>> {
        std::fs::read_dir(&self.path)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect()
    }

    fn entry(&self, name: &OsStr) -> io::Result<Entry<Self>> {
        let path = self.path.join(name);
        let access = DELETE | FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES;
        let file = match open(&path, access) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Entry::Missing),
            Err(error) => return Err(error),
        };
        if is_plain_folder(&file)? {
            Ok(Entry::Folder(Self {
                path,
                file,
                _parents: Vec::new(),
            }))
        } else {
            Ok(Entry::Other(file))
        }
    }

    fn remove(&self, _name: &OsStr, entry: Entry<Self>) -> io::Result<()> {
        match entry {
            Entry::Missing => Ok(()),
            Entry::Folder(folder) => delete(&folder.file),
            Entry::Other(file) => delete(&file),
        }
    }
}

/// Deletes what `file` is open on, at once even while others have it open with leave to
/// delete it, read-only or not.
fn delete(file: &File) -> io::Result<()> {
    let info = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    match set(file, FileDispositionInfoEx, &info) {
        Err(error) if is_unsupported(&error) => {}
        done => return done,
    }
    // Windows before 10 1809, and file systems without it (FAT): once the last handle closes.
    clear_read_only(file)?;
    set(
        file,
        FileDispositionInfo,
        &FILE_DISPOSITION_INFO { DeleteFile: true },
    )
}

fn is_unsupported(error: &io::Error) -> bool {
    let code = error
        .raw_os_error()
        .and_then(|code| u32::try_from(code).ok());
    matches!(
        code,
        Some(ERROR_INVALID_PARAMETER | ERROR_NOT_SUPPORTED | ERROR_INVALID_FUNCTION)
    )
}

fn clear_read_only(file: &File) -> io::Result<()> {
    let attributes = file.metadata()?.file_attributes();
    if attributes & FILE_ATTRIBUTE_READONLY == 0 {
        return Ok(());
    }
    let kept = attributes & !FILE_ATTRIBUTE_READONLY;
    // Times of 0 stay as they are.
    let info = FILE_BASIC_INFO {
        CreationTime: 0,
        LastAccessTime: 0,
        LastWriteTime: 0,
        ChangeTime: 0,
        FileAttributes: if kept == 0 {
            FILE_ATTRIBUTE_NORMAL
        } else {
            kept
        },
    };
    set(file, FileBasicInfo, &info)
}

fn set<T>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS, info: &T) -> io::Result<()> {
    let size = u32::try_from(std::mem::size_of::<T>()).map_err(|_| invalid("too large"))?;
    // SAFETY: `info` is a live value of the structure `class` names and `size` its size; the
    // handle stays open for the call.
    let done = unsafe {
        SetFileInformationByHandle(
            file.as_raw_handle(),
            class,
            std::ptr::from_ref(info).cast(),
            size,
        )
    };
    if done == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
