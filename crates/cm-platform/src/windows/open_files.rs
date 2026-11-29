//! Windows has no machine-wide limit of open files that every program shares, as macOS has in
//! `kern.maxfiles`, so there is nothing to read and the daemon does not watch it here.

use std::io;

/// The open files of every program on this computer, and the most it allows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpenFileCount {
    pub open: u64,
    pub limit: u64,
}

/// One program and how many files it has open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenFileHolder {
    pub pid: u32,
    pub name: String,
    pub open: u64,
}

pub fn open_file_count() -> io::Result<OpenFileCount> {
    Err(unsupported())
}

pub fn open_file_holders(_count: usize) -> io::Result<Vec<OpenFileHolder>> {
    Err(unsupported())
}

fn unsupported() -> io::Error {
    io::Error::new(
        io::ErrorKind::Unsupported,
        "Windows has no machine-wide limit of open files",
    )
}
