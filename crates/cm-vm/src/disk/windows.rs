//! What Windows offers for copies of disks.
#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io;
use std::ops::Range;
use std::os::windows::fs::OpenOptionsExt;
use std::os::windows::io::AsRawHandle;
use std::path::Path;

use windows_sys::Win32::Foundation::ERROR_MORE_DATA;
use windows_sys::Win32::Storage::FileSystem::{
    FILE_FLAG_NO_BUFFERING, FILE_FLAG_OPEN_REPARSE_POINT,
};
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Ioctl::{
    FILE_ALLOCATED_RANGE_BUFFER, FSCTL_QUERY_ALLOCATED_RANGES,
};

/// Opens a regular file to read past the system's cache: whole sectors only, to aligned memory.
pub(super) fn open_uncached(path: &Path) -> io::Result<File> {
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_NO_BUFFERING | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || cm_platform::is_reparse(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "not a regular file",
        ));
    }
    Ok(file)
}

/// The first part of `asked` that may hold something other than zeros.
pub(super) fn first_allocated(file: &File, asked: Range<u64>) -> io::Result<Option<Range<u64>>> {
    const SIZE: u32 = size_of::<FILE_ALLOCATED_RANGE_BUFFER>() as u32;
    let query = FILE_ALLOCATED_RANGE_BUFFER {
        FileOffset: asked.start as i64,
        Length: (asked.end - asked.start) as i64,
    };
    let mut found = FILE_ALLOCATED_RANGE_BUFFER::default();
    let mut returned = 0u32;
    // SAFETY: the handle is owned and valid. The call reads one range from `query` and writes at
    // most one to `found`, and both outlive it.
    let is_all = unsafe {
        DeviceIoControl(
            file.as_raw_handle(),
            FSCTL_QUERY_ALLOCATED_RANGES,
            (&raw const query).cast(),
            SIZE,
            (&raw mut found).cast(),
            SIZE,
            &mut returned,
            std::ptr::null_mut(),
        )
    } != 0;
    if !is_all {
        let error = io::Error::last_os_error();
        // More ranges follow than the one there is room for.
        let has_more = error.raw_os_error() == Some(ERROR_MORE_DATA as i32);
        if !has_more || returned < SIZE {
            return Err(error);
        }
    }
    Ok((returned >= SIZE).then(|| {
        let start = found.FileOffset as u64;
        start..start + found.Length as u64
    }))
}
