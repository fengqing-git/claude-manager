#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::mem::{align_of, size_of};
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::ptr::{addr_of_mut, copy_nonoverlapping, null_mut};

use windows_sys::Wdk::Storage::FileSystem::{
    FILE_RENAME_INFORMATION, FileRenameInformation, NtSetInformationFile,
};
use windows_sys::Win32::Foundation::RtlNtStatusToDosError;
use windows_sys::Win32::Storage::FileSystem::{
    DELETE, FILE_FLAG_OPEN_REPARSE_POINT, FILE_GENERIC_WRITE, FILE_READ_ATTRIBUTES, FILE_SHARE_READ,
};
use windows_sys::Win32::System::IO::IO_STATUS_BLOCK;

use crate::atomic_replace_policy::{buffer_length, rename_result, same_source, target_name};

fn path_text(path: &Path) -> io::Result<&str> {
    path.to_str()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid replacement path"))
}

/// A synchronous temporary file, pinned until replacement within its original directory.
pub struct WindowsAtomicFile {
    file: File,
    name: Vec<u16>,
}

impl WindowsAtomicFile {
    pub fn open(source: &Path, destination: &Path) -> io::Result<Self> {
        let name = target_name(path_text(source)?, path_text(destination)?)?;
        let file = OpenOptions::new()
            .write(true)
            .access_mode(FILE_GENERIC_WRITE | DELETE | FILE_READ_ATTRIBUTES)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .create(true)
            .open(source)?;
        if !file.metadata()?.is_file() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        crate::check_owned_file(&file)?;
        let opened = crate::folder::kernel_path(&file)?;
        if !same_source(path_text(source)?, path_text(&opened)?)? {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "temporary file path changed",
            ));
        }
        file.set_len(0)?;
        Ok(Self { file, name })
    }

    pub fn sync_all(&self) -> io::Result<()> {
        self.file.sync_all()
    }

    pub fn replace(self) -> io::Result<()> {
        const { assert!(align_of::<FILE_RENAME_INFORMATION>() <= align_of::<usize>()) };
        let (name_bytes, total) =
            buffer_length(size_of::<FILE_RENAME_INFORMATION>(), self.name.len())?;
        let mut storage = vec![0usize; (total as usize).div_ceil(size_of::<usize>())];
        let information = storage.as_mut_ptr().cast::<FILE_RENAME_INFORMATION>();
        // SAFETY: storage is aligned, zeroed, and sized for the header and UTF-16 name.
        unsafe {
            (*information).Anonymous.ReplaceIfExists = true;
            (*information).RootDirectory = null_mut();
            (*information).FileNameLength = name_bytes;
            copy_nonoverlapping(
                self.name.as_ptr(),
                addr_of_mut!((*information).FileName).cast::<u16>(),
                self.name.len(),
            );
        }
        let mut io = IO_STATUS_BLOCK::default();
        // SAFETY: this synchronous, DELETE-capable handle stays pinned through the call.
        let status = unsafe {
            NtSetInformationFile(
                self.file.as_raw_handle(),
                &mut io,
                information.cast(),
                total,
                FileRenameInformation,
            )
        };
        rename_result(status, |status| {
            // SAFETY: RtlNtStatusToDosError accepts any NTSTATUS value.
            unsafe { RtlNtStatusToDosError(status) }
        })
    }
}

impl Write for WindowsAtomicFile {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.file.write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.file.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_BACKUP_SEMANTICS;

    fn fixture() -> (tempfile::TempDir, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let directory = root.path().join("private");
        crate::create_private_dir(&directory).unwrap();
        (root, directory)
    }

    #[test]
    fn replaces_under_the_original_read_only_parent_pin() {
        let (_root, directory) = fixture();
        let source = directory.join("instance.json.tmp");
        let destination = directory.join("instance.json");
        std::fs::write(&destination, b"old").unwrap();
        let _pin = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(&directory)
            .unwrap();
        let mut file = WindowsAtomicFile::open(&source, &destination).unwrap();
        assert!(std::fs::rename(&source, directory.join("moved.tmp")).is_err());
        assert!(OpenOptions::new().write(true).open(&source).is_err());
        file.write_all(b"new").unwrap();
        file.sync_all().unwrap();
        file.replace().unwrap();
        assert_eq!(std::fs::read(&destination).unwrap(), b"new");
        assert!(!source.exists());
    }

    #[test]
    fn destination_pin_rejects_replacement_and_preserves_both_files() {
        let (_root, directory) = fixture();
        let source = directory.join("instance.json.tmp");
        let destination = directory.join("instance.json");
        std::fs::write(&destination, b"old").unwrap();
        let _pin = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .open(&destination)
            .unwrap();
        let mut file = WindowsAtomicFile::open(&source, &destination).unwrap();
        file.write_all(b"new").unwrap();
        file.sync_all().unwrap();
        assert!(file.replace().is_err());
        assert_eq!(std::fs::read(&destination).unwrap(), b"old");
        assert_eq!(std::fs::read(&source).unwrap(), b"new");
    }

    #[test]
    fn rejects_a_linked_temporary_before_truncating_it() {
        let (_root, directory) = fixture();
        let source = directory.join("instance.json.tmp");
        let destination = directory.join("instance.json");
        let original = directory.join("original");
        std::fs::write(&original, b"preserve").unwrap();
        std::fs::hard_link(&original, &source).unwrap();
        assert!(WindowsAtomicFile::open(&source, &destination).is_err());
        assert_eq!(std::fs::read(&original).unwrap(), b"preserve");
        assert_eq!(std::fs::read(&source).unwrap(), b"preserve");
    }
}
