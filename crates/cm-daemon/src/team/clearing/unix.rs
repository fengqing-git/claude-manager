//! The steps of deleting on macOS (and in tests on Linux): a folder is a descriptor held open,
//! and every step is taken from it with a link never followed.

use std::ffi::{OsStr, OsString};
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::ffi::OsStrExt;
use std::path::{Component, Path};

use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, openat};
use nix::libc::dev_t;
use nix::sys::stat::{FileStat, Mode, SFlag, fstat, fstatat};
use nix::unistd::{UnlinkatFlags, unlinkat};

use super::remove::{self, Entry};

const FOLDER: OFlag = OFlag::O_RDONLY
    .union(OFlag::O_DIRECTORY)
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_CLOEXEC);

pub(super) struct Folder {
    fd: OwnedFd,
    disk: dev_t,
}

fn is_folder(about: &FileStat) -> bool {
    SFlag::from_bits_truncate(about.st_mode & SFlag::S_IFMT.bits()) == SFlag::S_IFDIR
}

impl remove::Folder for Folder {
    type Other = ();
    type Disk = dev_t;

    fn open(path: &Path) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "the path is not absolute",
            ));
        }
        let mut fd = nix::fcntl::open("/", FOLDER, Mode::empty())?;
        for component in path.components() {
            match component {
                Component::RootDir => {}
                Component::Normal(name) => fd = openat(&fd, name, FOLDER, Mode::empty())?,
                _ => {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "the path has . or ..",
                    ));
                }
            }
        }
        let disk = fstat(&fd)?.st_dev;
        Ok(Self { fd, disk })
    }

    fn disk(&self) -> dev_t {
        self.disk
    }

    fn names(&self) -> io::Result<Vec<OsString>> {
        // A listing of its own: an earlier one may have read to the end.
        let fd = openat(&self.fd, ".", FOLDER, Mode::empty())?;
        let mut listing = nix::dir::Dir::from_fd(fd)?;
        let mut names = Vec::new();
        for entry in listing.iter() {
            let entry = entry?;
            let name = entry.file_name().to_bytes();
            if name != b"." && name != b".." {
                names.push(OsStr::from_bytes(name).to_owned());
            }
        }
        Ok(names)
    }

    fn entry(&self, name: &OsStr) -> io::Result<Entry<Self>> {
        let about = match fstatat(&self.fd, name, AtFlags::AT_SYMLINK_NOFOLLOW) {
            Ok(about) => about,
            Err(Errno::ENOENT) => return Ok(Entry::Missing),
            Err(errno) => return Err(errno.into()),
        };
        if !is_folder(&about) {
            return Ok(Entry::Other(()));
        }
        let fd = match openat(&self.fd, name, FOLDER, Mode::empty()) {
            Ok(fd) => fd,
            Err(Errno::ENOENT) => return Ok(Entry::Missing),
            // A link or a file took its place meanwhile: it goes as it is.
            Err(Errno::ELOOP | Errno::ENOTDIR) => return Ok(Entry::Other(())),
            Err(errno) => return Err(errno.into()),
        };
        let opened = fstat(&fd)?;
        if (opened.st_dev, opened.st_ino) != (about.st_dev, about.st_ino) {
            return Err(io::Error::other("another folder took its place"));
        }
        Ok(Entry::Folder(Self {
            fd,
            disk: opened.st_dev,
        }))
    }

    fn remove(&self, name: &OsStr, entry: Entry<Self>) -> io::Result<()> {
        let how = match entry {
            Entry::Missing => return Ok(()),
            Entry::Folder(_) => UnlinkatFlags::RemoveDir,
            Entry::Other(()) => UnlinkatFlags::NoRemoveDir,
        };
        drop(entry);
        match unlinkat(&self.fd, name, how) {
            Ok(()) | Err(Errno::ENOENT) => Ok(()),
            Err(errno) => Err(errno.into()),
        }
    }
}
