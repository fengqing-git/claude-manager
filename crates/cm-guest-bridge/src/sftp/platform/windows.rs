#![allow(unsafe_code)]
use cm_conversations::Stamp;
use std::ffi::{OsStr, OsString};
use std::fs::{File, Metadata, OpenOptions};
use std::io;
use std::os::windows::{
    ffi::OsStrExt,
    fs::{MetadataExt, OpenOptionsExt},
    io::AsRawHandle,
};
use std::path::{Component, Path, PathBuf, Prefix};
use windows_sys::Wdk::Storage::FileSystem::{
    FILE_INFORMATION_CLASS, FILE_RENAME_IGNORE_READONLY_ATTRIBUTE, FILE_RENAME_INFORMATION,
    FILE_RENAME_POSIX_SEMANTICS, FILE_RENAME_REPLACE_IF_EXISTS, FileRenameInformation,
    FileRenameInformationEx, NtSetInformationFile,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;
use windows_sys::Win32::{Foundation::*, Storage::FileSystem::*};
pub(in crate::sftp) struct Directory {
    file: File,
    path: PathBuf,
    parents: Vec<File>,
}
fn attributes(file: &File) -> io::Result<u32> {
    Ok(file.metadata()?.file_attributes())
}
fn information(file: &File) -> io::Result<BY_HANDLE_FILE_INFORMATION> {
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: A live file handle and correctly sized output structure are supplied.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(info)
}
fn identity_of(info: &BY_HANDLE_FILE_INFORMATION) -> (u64, u64) {
    (
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    )
}
pub(in crate::sftp) fn identity(file: &File) -> io::Result<(u64, u64)> {
    Ok(identity_of(&information(file)?))
}
fn is_plain_file(metadata: &Metadata) -> bool {
    metadata.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) == 0
}
fn stamp_of(metadata: &Metadata, identity: (u64, u64)) -> Stamp {
    // Windows times count from 1601 in units of 100 ns.
    let nanoseconds = |time: u64| i128::from(time) * 100;
    Stamp {
        identity,
        length: metadata.file_size(),
        modified: nanoseconds(metadata.last_write_time()),
        changed: nanoseconds(metadata.creation_time()),
    }
}
/// A listing notes no identity: the time a file was made stands for it.
fn listed_stamp(metadata: &Metadata) -> Stamp {
    stamp_of(metadata, (0, 0))
}
/// As [`Directory::files`] gives it.
pub(in crate::sftp) fn open_stamp(file: &File) -> io::Result<Stamp> {
    Ok(listed_stamp(&file.metadata()?))
}
pub(in crate::sftp) fn verify_regular(file: &File) -> io::Result<()> {
    let info = information(file)?;
    if info.nNumberOfLinks != 1
        || info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY) != 0
    {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "not a single-link shared file",
        ));
    }
    Ok(())
}
fn open(path: &Path, access: u32, flags: u32, parent: bool) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options
        .access_mode(access)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE | if parent { 0 } else { FILE_SHARE_DELETE })
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_BACKUP_SEMANTICS);
    if flags & 8 != 0 {
        options.write(true).create(true);
    }
    if flags & 32 != 0 {
        options.write(true).create_new(true);
    }
    options.open(path)
}
fn component(name: &OsStr) -> io::Result<()> {
    let text = name.to_str().ok_or_else(invalid)?;
    if text.is_empty()
        || text.contains(['\0', ':', '/', '\\'])
        || text.ends_with(['.', ' '])
        || matches!(text, "." | "..")
    {
        return Err(invalid());
    }
    let stem = text.split('.').next().unwrap_or("").to_ascii_uppercase();
    if matches!(
        stem.as_str(),
        "CON" | "NUL" | "AUX" | "PRN" | "CONIN$" | "CONOUT$"
    ) || (stem.len() == 4
        && (stem.starts_with("COM") || stem.starts_with("LPT"))
        && matches!(stem.as_bytes()[3], b'1'..=b'9'))
    {
        return Err(invalid());
    }
    Ok(())
}
impl Directory {
    pub fn root(path: &Path) -> io::Result<Self> {
        let mut parts = path.components();
        let Some(Component::Prefix(prefix)) = parts.next() else {
            return Err(invalid());
        };
        if !matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_))
            || parts.next() != Some(Component::RootDir)
        {
            return Err(invalid());
        }
        let mut path = PathBuf::from(prefix.as_os_str());
        path.push("\\");
        let file = open(&path, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, 0, true)?;
        let mut current = Self {
            file,
            path,
            parents: Vec::new(),
        };
        for part in parts {
            let Component::Normal(name) = part else {
                return Err(invalid());
            };
            current = current.child(name)?;
        }
        Ok(current)
    }
    pub fn file(&self) -> &File {
        &self.file
    }
    pub fn child(&self, name: &OsStr) -> io::Result<Self> {
        component(name)?;
        let path = self.path.join(name);
        let file = open(&path, FILE_LIST_DIRECTORY | FILE_READ_ATTRIBUTES, 0, true)?;
        let flags = attributes(&file)?;
        if flags & FILE_ATTRIBUTE_REPARSE_POINT != 0 || flags & FILE_ATTRIBUTE_DIRECTORY == 0 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "directory is not a plain shared folder",
            ));
        }
        let mut parents = self
            .parents
            .iter()
            .map(File::try_clone)
            .collect::<io::Result<Vec<_>>>()?;
        parents.push(self.file.try_clone()?);
        Ok(Self {
            file,
            path,
            parents,
        })
    }
    pub fn open(&self, name: &OsStr, flags: u32) -> io::Result<File> {
        component(name)?;
        let access = if flags & 2 != 0 {
            GENERIC_READ | GENERIC_WRITE
        } else {
            GENERIC_READ
        };
        let file = open(&self.path.join(name), access, flags, false)?;
        verify_regular(&file)?;
        if flags & 16 != 0 {
            file.set_len(0)?;
        }
        Ok(file)
    }
    pub fn metadata(&self, name: &OsStr) -> io::Result<std::fs::Metadata> {
        component(name)?;
        open(&self.path.join(name), FILE_READ_ATTRIBUTES, 0, false)?.metadata()
    }
    pub fn metadata_with_identity(
        &self,
        name: &OsStr,
    ) -> io::Result<(std::fs::Metadata, (u64, u64))> {
        component(name)?;
        let file = open(&self.path.join(name), FILE_READ_ATTRIBUTES, 0, false)?;
        Ok((file.metadata()?, identity(&file)?))
    }
    /// The identity of `name` when it is a plain directory; a reparse point is not followed.
    pub fn probe(&self, name: &OsStr) -> io::Result<Option<(u64, u64)>> {
        component(name)?;
        let file = match open(&self.path.join(name), FILE_READ_ATTRIBUTES, 0, false) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        let info = information(&file)?;
        if info.dwFileAttributes & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_DIRECTORY)
            != FILE_ATTRIBUTE_DIRECTORY
        {
            return Ok(None);
        }
        Ok(Some(identity_of(&info)))
    }
    pub fn link(&self, name: &OsStr) -> io::Result<bool> {
        Ok(self.metadata(name)?.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0)
    }
    pub fn names(&self) -> io::Result<Vec<OsString>> {
        let mut names = Vec::new();
        for entry in std::fs::read_dir(&self.path)? {
            let name = entry?.file_name();
            // A name this server never serves (a trailing dot, a device name) leaves the rest.
            if component(&name).is_err() {
                continue;
            }
            names.push(name);
            if names.len() > 100_000 {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "directory exceeds listing limit",
                ));
            }
        }
        Ok(names)
    }
    /// What tells that this folder changed.
    pub fn stamp(&self) -> io::Result<Stamp> {
        Ok(stamp_of(&self.file.metadata()?, identity(&self.file)?))
    }
    /// What tells that `name` changed, when it is a plain file.
    pub fn file_stamp(&self, name: &OsStr) -> io::Result<Option<Stamp>> {
        match self.metadata(name) {
            Ok(metadata) if is_plain_file(&metadata) => Ok(Some(listed_stamp(&metadata))),
            Ok(_) => Ok(None),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
    /// The plain files whose names `is_wanted`, as the folder itself notes them; `None` with
    /// more than `limit`.
    pub fn files(
        &self,
        limit: usize,
        is_wanted: impl Fn(&str) -> bool,
    ) -> io::Result<Option<Vec<(String, Stamp)>>> {
        let mut files = Vec::new();
        for (index, entry) in std::fs::read_dir(&self.path)?.enumerate() {
            let entry = entry?;
            if index >= 100_000 {
                return Ok(None);
            }
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !is_wanted(&name) || component(OsStr::new(&name)).is_err() {
                continue;
            }
            let metadata = match entry.metadata() {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            if !is_plain_file(&metadata) {
                continue;
            }
            if files.len() >= limit {
                return Ok(None);
            }
            files.push((name, listed_stamp(&metadata)));
        }
        Ok(Some(files))
    }
    pub fn mkdir(&self, name: &OsStr) -> io::Result<()> {
        component(name)?;
        std::fs::create_dir(self.path.join(name))
    }
    pub fn remove(&self, name: &OsStr, directory: bool) -> io::Result<()> {
        component(name)?;
        let file = open(
            &self.path.join(name),
            DELETE | FILE_READ_ATTRIBUTES,
            0,
            false,
        )?;
        let attrs = attributes(&file)?;
        if directory != (attrs & FILE_ATTRIBUTE_DIRECTORY != 0) {
            return Err(invalid());
        }
        let mut info = FILE_DISPOSITION_INFO_EX {
            Flags: FILE_DISPOSITION_FLAG_DELETE
                | FILE_DISPOSITION_FLAG_POSIX_SEMANTICS
                | FILE_DISPOSITION_FLAG_IGNORE_READONLY_ATTRIBUTE,
        };
        // SAFETY: This operates on the opened entry itself, including final reparse entries.
        if unsafe {
            SetFileInformationByHandle(
                file.as_raw_handle(),
                FileDispositionInfoEx,
                (&raw mut info).cast(),
                std::mem::size_of_val(&info) as u32,
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
    pub fn read_link(&self, name: &OsStr) -> io::Result<OsString> {
        component(name)?;
        Ok(std::fs::read_link(self.path.join(name))?.into_os_string())
    }
    pub fn symlink(&self, name: &OsStr, target: &OsStr) -> io::Result<()> {
        component(name)?;
        std::os::windows::fs::symlink_file(target, self.path.join(name))
    }
    pub fn rename(
        &self,
        old: &OsStr,
        target: &Directory,
        new: &OsStr,
        replace: bool,
    ) -> io::Result<()> {
        component(old)?;
        component(new)?;
        let file = open(
            &self.path.join(old),
            DELETE | FILE_READ_ATTRIBUTES,
            0,
            false,
        )?;
        let name: Vec<u16> = new.encode_wide().collect();
        let flags = if replace {
            FILE_RENAME_REPLACE_IF_EXISTS
                | FILE_RENAME_POSIX_SEMANTICS
                | FILE_RENAME_IGNORE_READONLY_ATTRIBUTE
        } else {
            0
        };
        let status = match set_rename(&file, &target.file, &name, FileRenameInformationEx, flags)? {
            // Volumes without the extended class (FAT, some filters) still take the classic one.
            STATUS_INVALID_INFO_CLASS
            | STATUS_INVALID_PARAMETER
            | STATUS_NOT_IMPLEMENTED
            | STATUS_NOT_SUPPORTED => set_rename(
                &file,
                &target.file,
                &name,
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
}
/// Renames `file` to `name` inside the directory `root`, resolved through that handle. This
/// calls `NtSetInformationFile` directly: on Windows 11 build 28000,
/// `SetFileInformationByHandle` refuses every rename relative to a directory handle with
/// ERROR_INVALID_PARAMETER, while the same request to the kernel succeeds.
fn set_rename(
    file: &File,
    root: &File,
    name: &[u16],
    class: FILE_INFORMATION_CLASS,
    flags: u32,
) -> io::Result<NTSTATUS> {
    let name_bytes = u32::try_from(name.len() * 2).map_err(|_| invalid())?;
    let size = (std::mem::offset_of!(FILE_RENAME_INFORMATION, FileName) + name.len() * 2)
        .max(std::mem::size_of::<FILE_RENAME_INFORMATION>());
    let length = u32::try_from(size).map_err(|_| invalid())?;
    let mut buffer = vec![0usize; size.div_ceil(std::mem::size_of::<usize>())];
    let info = buffer.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
    let mut status_block = IO_STATUS_BLOCK::default();
    // SAFETY: Aligned, zeroed storage contains the header and the complete UTF-16 component;
    // the classic class reads only the low byte of the flags (ReplaceIfExists). Both handles
    // stay open for the call, which completes synchronously on these synchronous handles.
    let status = unsafe {
        (*info).Anonymous.Flags = flags;
        (*info).RootDirectory = root.as_raw_handle();
        (*info).FileNameLength = name_bytes;
        std::ptr::copy_nonoverlapping(name.as_ptr(), (*info).FileName.as_mut_ptr(), name.len());
        NtSetInformationFile(
            file.as_raw_handle(),
            &mut status_block,
            info.cast(),
            length,
            class,
        )
    };
    Ok(status)
}
pub(in crate::sftp) fn mode(meta: &std::fs::Metadata) -> u32 {
    if meta.is_dir() {
        0o040755
    } else if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        0o120777
    } else {
        0o100000
            | if meta.permissions().readonly() {
                0o555
            } else {
                0o777
            }
    }
}
pub(in crate::sftp) fn permissions(file: &File, mode: u32) -> io::Result<()> {
    let mut permissions = file.metadata()?.permissions();
    permissions.set_readonly(mode & 0o222 == 0);
    file.set_permissions(permissions)
}
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, "invalid local shared path")
}
