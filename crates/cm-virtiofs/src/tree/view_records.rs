//! A library folder as its conversations' records are read from it: relative to the folder, as
//! it was when first opened, and never through a link.

use std::cell::OnceCell;
use std::fs::File;
use std::io;
use std::os::fd::{AsFd, OwnedFd};

use cm_conversations::{Source, Stamp, is_protected, nanoseconds};
use nix::dir::{Dir, Type};
use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, openat};
use nix::sys::stat::{FileStat, Mode, fstat, fstatat};

use super::attr::{self, Kind};

/// Entries read to find a folder's records, which Linux may fill without end.
const MAX_ENTRIES: usize = 1 << 17;

pub(super) struct LibraryFolder<'a, Fd> {
    root: &'a Fd,
    name: &'a str,
    opened: OnceCell<OwnedFd>,
}

impl<'a, Fd: AsFd> LibraryFolder<'a, Fd> {
    pub(super) fn new(root: &'a Fd, name: &'a str) -> Self {
        Self {
            root,
            name,
            opened: OnceCell::new(),
        }
    }

    fn folder(&self) -> nix::Result<&OwnedFd> {
        if let Some(folder) = self.opened.get() {
            return Ok(folder);
        }
        let flags = OFlag::O_RDONLY
            | OFlag::O_DIRECTORY
            | OFlag::O_NOFOLLOW
            | OFlag::O_CLOEXEC
            | OFlag::O_NONBLOCK;
        let folder = openat(self.root.as_fd(), self.name, flags, Mode::empty())?;
        Ok(self.opened.get_or_init(|| folder))
    }
}

impl<Fd: AsFd> Source for LibraryFolder<'_, Fd> {
    fn stamp(&self) -> io::Result<Stamp> {
        let stat = fstatat(self.root.as_fd(), self.name, AtFlags::AT_SYMLINK_NOFOLLOW)?;
        Ok(stamp(&stat))
    }

    fn records(&self, limit: usize) -> io::Result<Option<Vec<(String, Stamp)>>> {
        let folder = self.folder()?;
        let flags = OFlag::O_RDONLY | OFlag::O_DIRECTORY | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK;
        let mut listing = Dir::openat(folder, ".", flags, Mode::empty())?;
        let mut records = Vec::new();
        for (index, entry) in listing.iter().enumerate() {
            let entry = entry?;
            if index >= MAX_ENTRIES {
                return Ok(None);
            }
            let Ok(name) = entry.file_name().to_str() else {
                continue;
            };
            if !is_protected(name) || !matches!(entry.file_type(), Some(Type::File) | None) {
                continue;
            }
            let Some(stamp) = self.record(name)? else {
                continue;
            };
            if records.len() >= limit {
                return Ok(None);
            }
            records.push((name.to_owned(), stamp));
        }
        Ok(Some(records))
    }

    fn record(&self, name: &str) -> io::Result<Option<Stamp>> {
        match fstatat(self.folder()?, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
            Ok(stat) if Kind::of(&stat) == Kind::Regular => Ok(Some(stamp(&stat))),
            Ok(_) | Err(Errno::ENOENT) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    fn open(&self, name: &str) -> io::Result<Option<(File, Stamp)>> {
        let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC | OFlag::O_NONBLOCK;
        let record = match openat(self.folder()?, name, flags, Mode::empty()) {
            Ok(record) => record,
            // Gone, or swapped for something that is not a file, since the listing.
            Err(Errno::ENOENT | Errno::ELOOP) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let stat = fstat(&record)?;
        let is_file = Kind::of(&stat) == Kind::Regular;
        Ok(is_file.then(|| (File::from(record), stamp(&stat))))
    }
}

fn stamp(stat: &FileStat) -> Stamp {
    Stamp {
        identity: (attr::device(stat), stat.st_ino),
        length: u64::try_from(stat.st_size).unwrap_or(0),
        modified: nanoseconds(stat.st_mtime, stat.st_mtime_nsec),
        changed: nanoseconds(stat.st_ctime, stat.st_ctime_nsec),
    }
}
