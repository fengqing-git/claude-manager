//! A library project folder as its conversations' records are read from it.

use super::super::platform::{self, Directory};
use cm_conversations::{Source, Stamp, is_protected};
use std::ffi::OsStr;
use std::fs::File;
use std::io;

pub(super) struct LibraryFolder<'a>(pub(super) &'a Directory);

impl Source for LibraryFolder<'_> {
    fn stamp(&self) -> io::Result<Stamp> {
        self.0.stamp()
    }

    fn records(&self, limit: usize) -> io::Result<Option<Vec<(String, Stamp)>>> {
        match self.0.files(limit, is_protected) {
            Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(None),
            found => found,
        }
    }

    fn record(&self, name: &str) -> io::Result<Option<Stamp>> {
        self.0.file_stamp(OsStr::new(name))
    }

    fn open(&self, name: &str) -> io::Result<Option<(File, Stamp)>> {
        match self.0.open(OsStr::new(name), 1) {
            Ok(file) => {
                let stamp = platform::open_stamp(&file)?;
                Ok(Some((file, stamp)))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}
