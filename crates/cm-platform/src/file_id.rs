//! Stable volume/file identity from the handle that was actually opened.
use std::fs::File;
use std::io;

#[cfg(unix)]
pub fn file_link_count(file: &File) -> io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(file.metadata()?.nlink())
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub fn file_link_count(file: &File) -> io::Result<u64> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file and the writable information buffer remain live throughout the call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(u64::from(information.nNumberOfLinks))
}

#[cfg(unix)]
pub fn file_identity(file: &File) -> io::Result<(u64, u64)> {
    use std::os::unix::fs::MetadataExt;
    let metadata = file.metadata()?;
    Ok((metadata.dev(), metadata.ino()))
}

#[cfg(windows)]
#[allow(unsafe_code)]
pub fn file_identity(file: &File) -> io::Result<(u64, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut information = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: file is a live owned handle and information is sized writable storage.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut information) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok((
        u64::from(information.dwVolumeSerialNumber),
        (u64::from(information.nFileIndexHigh) << 32) | u64::from(information.nFileIndexLow),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_is_stable_for_an_open_file_and_changes_for_replacements() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file");
        std::fs::write(&path, b"old").unwrap();
        let first = File::open(&path).unwrap();
        let original = file_identity(&first).unwrap();
        assert_eq!(
            original,
            file_identity(&File::open(&path).unwrap()).unwrap()
        );
        std::fs::rename(&path, directory.path().join("previous")).unwrap();
        std::fs::write(&path, b"new").unwrap();
        assert_eq!(original, file_identity(&first).unwrap());
        assert_ne!(
            original,
            file_identity(&File::open(&path).unwrap()).unwrap()
        );
    }
}
