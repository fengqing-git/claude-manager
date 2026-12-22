//! What macOS offers for copies of disks only through `fcntl`.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;
use std::ops::Range;
use std::os::fd::AsRawFd;

/// Keeps what is read and written through `file` from now on out of the system's cache.
pub(super) fn skip_cache(file: &File) -> io::Result<()> {
    // SAFETY: the descriptor belongs to `file`, which stays open for the call, and the command
    // takes a number.
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_NOCACHE, 1) };
    match check(result) {
        Err(error) if error.raw_os_error() == Some(libc::ENOTSUP) => Ok(()),
        other => other,
    }
}

/// Frees the room `range` takes, which must start and end on a block of the file system. It
/// reads as zeros from then on.
pub(super) fn punch_hole(file: &File, range: Range<u64>) -> io::Result<()> {
    let hole = libc::fpunchhole_t {
        fp_flags: 0,
        reserved: 0,
        fp_offset: range.start as libc::off_t,
        fp_length: (range.end - range.start) as libc::off_t,
    };
    // SAFETY: the descriptor belongs to `file`, which stays open for the call, and the command
    // only reads `hole`, which outlives it.
    let result = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_PUNCHHOLE, &raw const hole) };
    check(result)
}

fn check(result: libc::c_int) -> io::Result<()> {
    if result == -1 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
