//! Windows handle operations. Ancestor handles exclude delete sharing for the operation.
#![allow(unsafe_code)]
use super::super::{Kind, Meta};
use std::ffi::{OsStr, OsString};
use std::fs::{File, OpenOptions};
use std::io;
use std::mem::size_of;
use std::os::windows::{ffi::OsStrExt, fs::OpenOptionsExt, io::AsRawHandle};
use std::path::{Component, Path, PathBuf, Prefix};
use std::time::{Duration, UNIX_EPOCH};
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_INFORMATION_CLASS, FILE_RENAME_IGNORE_READONLY_ATTRIBUTE, FILE_RENAME_INFORMATION,
    FILE_RENAME_POSIX_SEMANTICS, FILE_RENAME_REPLACE_IF_EXISTS, FileRenameInformation,
    FileRenameInformationEx, NtSetInformationFile,
};
use windows_sys::Win32::Foundation::{
    HANDLE, NTSTATUS, RtlNtStatusToDosError, STATUS_INVALID_INFO_CLASS, STATUS_INVALID_PARAMETER,
    STATUS_NOT_IMPLEMENTED, STATUS_NOT_SUPPORTED,
};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

pub(super) fn wide(value: &OsStr) -> io::Result<Vec<u16>> {
    let mut value: Vec<u16> = value.encode_wide().collect();
    if value.contains(&0) {
        return Err(invalid("path contains NUL"));
    }
    value.push(0);
    Ok(value)
}

pub(super) fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

pub(super) fn handle(file: &File) -> HANDLE {
    file.as_raw_handle()
}

pub(super) fn missing(error: &io::Error) -> bool {
    matches!(error.raw_os_error(), Some(2 | 3))
}

pub(super) fn open(path: &Path, access: u32, create: bool, parent: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options
        .access_mode(access)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | if parent { 0 } else { FILE_SHARE_DELETE })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
    if create {
        options.write(true).create_new(true);
    }
    options.open(path)
}

pub(super) fn info<T: Default>(file: &File, class: FILE_INFO_BY_HANDLE_CLASS) -> io::Result<T> {
    let mut result = T::default();
    // SAFETY: The caller pairs the information class with its fixed Windows SDK structure.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            handle(file),
            class,
            (&raw mut result).cast(),
            size_of::<T>() as u32,
        )
    };
    if ok == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(result)
}

pub(super) fn meta(file: &File) -> io::Result<Meta> {
    let tag: FILE_ATTRIBUTE_TAG_INFO = info(file, FileAttributeTagInfo)?;
    let basic: FILE_BASIC_INFO = info(file, FileBasicInfo)?;
    let standard: FILE_STANDARD_INFO = info(file, FileStandardInfo)?;
    let kind = if tag.FileAttributes & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        if matches!(tag.ReparseTag, 0xa0000003 | 0xa000000c) {
            Kind::Symlink
        } else {
            Kind::Other
        }
    } else if tag.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0 {
        Kind::Directory
    } else {
        Kind::File
    };
    let ticks = basic.ChangeTime.saturating_sub(116_444_736_000_000_000);
    let changed = u64::try_from(ticks)
        .map(|ticks| {
            UNIX_EPOCH + Duration::new(ticks / 10_000_000, ((ticks % 10_000_000) * 100) as u32)
        })
        .unwrap_or(UNIX_EPOCH);
    Ok(Meta {
        kind,
        mode: if tag.FileAttributes & FILE_ATTRIBUTE_READONLY != 0 {
            0o555
        } else {
            0o777
        },
        size: u64::try_from(standard.EndOfFile).unwrap_or(0),
        changed,
    })
}

pub(super) struct Parent {
    pub(super) path: PathBuf,
    pub(super) name: OsString,
    // Every ancestor remains pinned until the final operation completes.
    held: Vec<File>,
}
impl Parent {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        let parent = path.parent().ok_or_else(|| invalid("path has no parent"))?;
        let name = path
            .file_name()
            .ok_or_else(|| invalid("path has no file name"))?
            .to_owned();
        validate_component(&name)?;
        let held = directories(parent)?;
        Ok(Self {
            path: parent.to_owned(),
            name,
            held,
        })
    }
    pub(super) fn directory(&self) -> &File {
        &self.held[self.held.len() - 1]
    }
    pub(super) fn child(&self, name: &OsStr) -> PathBuf {
        self.path.join(name)
    }
}

pub(super) fn validate_component(name: &OsStr) -> io::Result<()> {
    let units: Vec<u16> = name.encode_wide().collect();
    if units.is_empty()
        || units.iter().any(|x| matches!(*x, 0 | 47 | 58 | 92))
        || matches!(units.last(), Some(32 | 46))
        || name == "."
        || name == ".."
    {
        return Err(invalid("unsupported Windows path component"));
    }
    let text = name.to_string_lossy();
    let stem = text
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || (stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && matches!(stem.as_bytes()[3], b'1'..=b'9'))
    {
        return Err(invalid("Windows device names are not filesystem entries"));
    }
    Ok(())
}

pub(super) fn directories(path: &Path) -> io::Result<Vec<File>> {
    let mut components = path.components();
    let Some(Component::Prefix(prefix)) = components.next() else {
        return Err(invalid("an absolute local drive path is required"));
    };
    if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
        || components.next() != Some(Component::RootDir)
    {
        return Err(invalid("network and device paths are not guarded folders"));
    }
    let mut current = PathBuf::from(prefix.as_os_str());
    current.push("\\");
    let mut held = vec![open_directory(&current)?];
    for component in components {
        let Component::Normal(name) = component else {
            return Err(invalid("path is not normalized"));
        };
        validate_component(name)?;
        current.push(name);
        held.push(open_directory(&current)?);
    }
    Ok(held)
}

fn open_directory(path: &Path) -> io::Result<File> {
    let file = open(
        path,
        FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES,
        false,
        true,
    )?;
    if meta(&file)?.kind != Kind::Directory {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "directory is a reparse point or not a directory",
        ));
    }
    Ok(file)
}

/// Renames the opened object to `name` inside the pinned parent, resolved through the parent's
/// handle rather than a path. This calls `NtSetInformationFile` directly: on Windows 11 build
/// 28000, `SetFileInformationByHandle` refuses every rename relative to a directory handle with
/// ERROR_INVALID_PARAMETER, while the same request to the kernel succeeds.
pub(super) fn rename(file: &File, parent: &Parent, name: &OsStr, replace: bool) -> io::Result<()> {
    validate_component(name)?;
    let units: Vec<u16> = name.encode_wide().collect();
    let flags = if replace {
        FILE_RENAME_REPLACE_IF_EXISTS
            | FILE_RENAME_POSIX_SEMANTICS
            | FILE_RENAME_IGNORE_READONLY_ATTRIBUTE
    } else {
        0
    };
    let status = match set_rename(file, parent, &units, FileRenameInformationEx, flags)? {
        // Volumes without the extended class (FAT, some filters) still take the classic one.
        STATUS_INVALID_INFO_CLASS
        | STATUS_INVALID_PARAMETER
        | STATUS_NOT_IMPLEMENTED
        | STATUS_NOT_SUPPORTED => set_rename(
            file,
            parent,
            &units,
            FileRenameInformation,
            u32::from(replace),
        )?,
        status => status,
    };
    if status < 0 {
        // SAFETY: RtlNtStatusToDosError accepts any NTSTATUS value.
        let code = unsafe { RtlNtStatusToDosError(status) };
        return Err(io::Error::from_raw_os_error(code as i32));
    }
    Ok(())
}

fn set_rename(
    file: &File,
    parent: &Parent,
    units: &[u16],
    class: FILE_INFORMATION_CLASS,
    flags: u32,
) -> io::Result<NTSTATUS> {
    let name_bytes = u32::try_from(units.len() * 2).map_err(|_| invalid("file name too long"))?;
    let offset = std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName);
    let size = (offset + units.len() * 2).max(size_of::<FILE_RENAME_INFORMATION>());
    let length = u32::try_from(size).map_err(|_| invalid("file name too long"))?;
    let mut buffer = vec![0usize; size.div_ceil(size_of::<usize>())];
    let pointer = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut status_block = IO_STATUS_BLOCK::default();
    // SAFETY: The aligned, zeroed allocation covers the header and the counted UTF-16 name;
    // the classic class reads only the low byte of the flags (ReplaceIfExists). Both handles
    // stay open for the call, which completes synchronously on these synchronous handles.
    let status = unsafe {
        (*pointer).Anonymous.Flags = flags;
        (*pointer).RootDirectory = handle(parent.directory());
        (*pointer).FileNameLength = name_bytes;
        std::ptr::copy_nonoverlapping(
            units.as_ptr(),
            (*pointer).FileName.as_mut_ptr(),
            units.len(),
        );
        NtSetInformationFile(
            handle(file),
            &mut status_block,
            pointer.cast(),
            length,
            class,
        )
    };
    Ok(status)
}

pub(super) fn remove(file: &File) -> io::Result<()> {
    let mut disposition = FILE_DISPOSITION_INFO_EX {
        Flags: FILE_DISPOSITION_FLAG_DELETE
            | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
            | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
    };
    // SAFETY: The structure matches FileDispositionInfoEx and remains live for this call.
    if unsafe {
        SetFileInformationByHandle(
            handle(file),
            FileDispositionInfoEx,
            (&raw mut disposition).cast(),
            size_of::<FILE_DISPOSITION_INFO_EX>() as u32,
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
