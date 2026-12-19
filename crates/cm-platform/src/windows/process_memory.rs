//! How much memory this computer has, for the limits the daemon keeps on the programs it starts.
#![allow(unsafe_code)]

use std::io;
use std::mem::size_of;

use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

/// The installed memory in bytes.
pub fn physical_memory_bytes() -> io::Result<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is writable and carries the length the call requires.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(status.ullTotalPhys)
}

/// Memory this computer can hand out now without paging anything out: free and standby pages.
pub fn available_memory_bytes() -> io::Result<u64> {
    let mut status = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: `status` is writable and carries the length the call requires.
    if unsafe { GlobalMemoryStatusEx(&mut status) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(status.ullAvailPhys)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reports_the_installed_memory() {
        assert!(physical_memory_bytes().unwrap() >= 1 << 30);
    }

    #[test]
    fn available_memory_is_part_of_the_installed() {
        let available = available_memory_bytes().unwrap();
        assert!(available > 0);
        assert!(available <= physical_memory_bytes().unwrap());
    }
}
