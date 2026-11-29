#![allow(unsafe_code)]
use super::super::reparse;
use super::handles::{self, handle, info, open, wide};
use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{FSCTL_GET_REPARSE_POINT, FSCTL_SET_REPARSE_POINT};

pub(crate) fn link_path(target: &[u8]) -> io::Result<PathBuf> {
    reparse::decode(target).map(|target| PathBuf::from(target.path))
}
pub(super) fn read(file: &File) -> io::Result<Vec<u8>> {
    let mut buffer = vec![0u8; reparse::LIMIT];
    let mut returned = 0;
    // SAFETY: This synchronous call writes only within the counted live output buffer.
    if unsafe {
        DeviceIoControl(
            handle(file),
            FSCTL_GET_REPARSE_POINT,
            std::ptr::null(),
            0,
            buffer.as_mut_ptr().cast(),
            buffer.len() as u32,
            &raw mut returned,
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error());
    }
    buffer.truncate(returned as usize);
    let attributes: FILE_ATTRIBUTE_TAG_INFO = info(file, FileAttributeTagInfo)?;
    reparse::encode(
        &buffer,
        attributes.FileAttributes & FILE_ATTRIBUTE_DIRECTORY != 0,
    )
}

pub(super) fn create(path: &Path, stored: &[u8]) -> io::Result<File> {
    let target = reparse::decode(stored)?;
    if target.tag == reparse::SYMLINK {
        let path_wide = wide(path.as_os_str())?;
        let target_wide = wide(std::ffi::OsStr::new(&target.path))?;
        let flags = SYMBOLIC_LINK_FLAG_ALLOW_UNPRIVILEGED_CREATE
            | if target.directory {
                SYMBOLIC_LINK_FLAG_DIRECTORY
            } else {
                0
            };
        // SAFETY: Both UTF-16 strings are terminated; no borrowed buffers survive this call.
        if !unsafe { CreateSymbolicLinkW(path_wide.as_ptr(), target_wide.as_ptr(), flags) } {
            return Err(io::Error::last_os_error());
        }
    } else {
        std::fs::create_dir(path)?;
    }
    let file = match open(path, GENERIC_READ | GENERIC_WRITE | DELETE, false, false) {
        Ok(file) => file,
        Err(error) => {
            if target.directory {
                let _ = std::fs::remove_dir(path);
            } else {
                let _ = std::fs::remove_file(path);
            }
            return Err(error);
        }
    };
    let result = if target.tag == reparse::JUNCTION {
        let mut returned = 0;
        // SAFETY: The validated reparse buffer has exactly the Windows SDK counted layout.
        if unsafe {
            DeviceIoControl(
                handle(&file),
                FSCTL_SET_REPARSE_POINT,
                target.raw.as_ptr().cast(),
                target.raw.len() as u32,
                std::ptr::null_mut(),
                0,
                &raw mut returned,
                std::ptr::null_mut(),
            )
        } == 0
        {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    } else {
        Ok(())
    };
    if let Err(error) = result.and_then(|()| {
        if read(&file)? == stored {
            Ok(())
        } else {
            Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "symbolic link did not round-trip",
            ))
        }
    }) {
        let _ = handles::remove(&file);
        return Err(error);
    }
    Ok(file)
}
