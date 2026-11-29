//! What a folder path really refers to: its canonical spelling and its identity.
#![allow(unsafe_code)]

use std::ffi::OsString;
use std::fs::{File, Metadata};
use std::io;
use std::os::windows::ffi::OsStringExt;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use cm_model::FolderIdentity;
use thiserror::Error;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderInfo {
    /// Absolute path with symbolic links resolved, spelled exactly as stored on disk.
    pub path: String,
    pub identity: FolderIdentity,
}

#[derive(Debug, Error)]
pub enum FolderError {
    #[error("{} does not exist", path.display())]
    Missing {
        path: PathBuf,
        /// The disk the path is on is not connected, rather than the folder gone from it. Not
        /// told apart on Windows.
        is_disk_missing: bool,
    },
    #[error("{} is not a folder", path.display())]
    NotADirectory { path: PathBuf },
    #[error("access to {} was denied ({})", path.display(), os_error_code(source))]
    AccessDenied {
        path: PathBuf,
        denial: Denial,
        #[source]
        source: io::Error,
    },
    #[error("{} is not valid UTF-8", path.display())]
    NotUtf8 { path: PathBuf },
    #[error("could not inspect {}", path.display())]
    Io {
        path: PathBuf,
        #[source]
        source: io::Error,
    },
}

/// Why the system kept this program out of a folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Denial {
    /// The system refused this program whatever the folder's permissions say.
    Refused,
    /// The folder's own permissions keep this user out.
    NoPermission,
}

impl FolderError {
    /// The system's error behind the failure, when there was one.
    pub fn os_error(&self) -> Option<&io::Error> {
        match self {
            Self::AccessDenied { source, .. } | Self::Io { source, .. } => Some(source),
            Self::Missing { .. } | Self::NotADirectory { .. } | Self::NotUtf8 { .. } => None,
        }
    }
}

/// `error`'s name for 「詳細資訊」: the Win32 code's name when it is a common one.
pub fn os_error_code(error: &io::Error) -> String {
    match error.raw_os_error() {
        Some(5) => "ERROR_ACCESS_DENIED".to_owned(),
        Some(32) => "ERROR_SHARING_VIOLATION".to_owned(),
        Some(code) => format!("os error {code}"),
        None => format!("{:?}", error.kind()),
    }
}

/// Opens `path` and describes what was opened. The canonical path and the identity both come
/// from the same open descriptor, so they always describe the same folder.
pub fn inspect_folder(path: &Path) -> Result<FolderInfo, FolderError> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS)
        .open(path)
        .map_err(|error| classify(path, error))?;
    let metadata = file.metadata().map_err(|error| classify(path, error))?;
    if !metadata.is_dir() {
        return Err(FolderError::NotADirectory {
            path: path.to_owned(),
        });
    }
    let canonical = kernel_path(&file).map_err(|error| classify(path, error))?;
    let canonical = canonical
        .into_os_string()
        .into_string()
        .map_err(|raw| FolderError::NotUtf8 { path: raw.into() })?;
    Ok(FolderInfo {
        path: canonical,
        identity: identity(&file, &metadata).map_err(|error| classify(path, error))?,
    })
}

fn classify(path: &Path, error: io::Error) -> FolderError {
    let path = path.to_owned();
    match error.kind() {
        io::ErrorKind::NotFound => FolderError::Missing {
            path,
            is_disk_missing: false,
        },
        io::ErrorKind::NotADirectory => FolderError::NotADirectory { path },
        // Windows says access denied alike for the folder's permissions and for ransomware
        // protection; the Windows texts cover both.
        io::ErrorKind::PermissionDenied => FolderError::AccessDenied {
            path,
            denial: Denial::NoPermission,
            source: error,
        },
        _ => FolderError::Io {
            path,
            source: error,
        },
    }
}

fn identity(file: &File, metadata: &Metadata) -> io::Result<FolderIdentity> {
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file is open and info is writable for the complete structure.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(FolderIdentity {
        file_id: (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
        birth_ns: metadata.created().map_or(0, nanos_since_epoch),
    })
}

fn nanos_since_epoch(time: SystemTime) -> i64 {
    match time.duration_since(UNIX_EPOCH) {
        Ok(after) => i64::try_from(after.as_nanos()).unwrap_or(i64::MAX),
        Err(before) => i64::try_from(before.duration().as_nanos()).map_or(i64::MIN, |n| -n),
    }
}

/// The nearest folder at or above `path` that contains `.git`.
pub fn repository_root(path: &Path) -> Option<PathBuf> {
    path.ancestors()
        .find(|folder| folder.join(".git").exists())
        .map(Path::to_path_buf)
}

/// The path the kernel has for an open file (`F_GETPATH`).
pub(crate) fn kernel_path(file: &File) -> io::Result<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::GetFinalPathNameByHandleW;
    let mut buffer = vec![0u16; 32768];
    // SAFETY: file is open and the buffer has the full writable length passed to Win32.
    let len = unsafe {
        GetFinalPathNameByHandleW(
            file.as_raw_handle(),
            buffer.as_mut_ptr(),
            buffer.len() as u32,
            0,
        )
    };
    if len == 0 {
        return Err(io::Error::last_os_error());
    }
    if len as usize >= buffer.len() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "canonical path is too long",
        ));
    }
    buffer.truncate(len as usize);
    Ok(PathBuf::from(OsString::from_wide(&buffer)))
}
