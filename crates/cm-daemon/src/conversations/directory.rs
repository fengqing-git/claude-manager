//! Conversation folders read through an open handle and never through a link: a project folder
//! is opened without following one, and what is in it is listed, looked at and opened relative
//! to that handle, so a folder swapped for a link after it was listed cannot point a read
//! elsewhere. The two sides of the view (the library and the account's own folder) are opened
//! where the settings put them. Windows has no such handles in std; there each step looks at
//! the path again, refusing links (reparse points) as before. Blocking.

use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

#[cfg(unix)]
use nix::errno::Errno;
#[cfg(unix)]
use nix::fcntl::{AtFlags, OFlag};
#[cfg(unix)]
use nix::sys::stat::{FileStat, Mode};

#[cfg(unix)]
const READ: OFlag = OFlag::O_RDONLY
    .union(OFlag::O_CLOEXEC)
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_NONBLOCK);

/// What an entry is, its link never followed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Folder,
    File,
    Other,
}

/// What an entry was when looked at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stat {
    pub(super) kind: Kind,
    pub(super) len: u64,
    pub(super) modified: Option<SystemTime>,
    /// Without inodes (Windows), when it was made, which tells a replaced file from a grown
    /// one as well.
    pub(super) inode: u64,
}

impl Stat {
    fn of(metadata: &fs::Metadata) -> Self {
        let kind = if metadata.is_dir() {
            Kind::Folder
        } else if metadata.is_file() {
            Kind::File
        } else {
            Kind::Other
        };
        #[cfg(unix)]
        let inode = std::os::unix::fs::MetadataExt::ino(metadata);
        #[cfg(not(unix))]
        let inode = metadata
            .created()
            .ok()
            .and_then(|created| created.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map_or(0, |since| {
                u64::try_from(since.as_nanos()).unwrap_or(u64::MAX)
            });
        Self {
            kind,
            len: metadata.len(),
            modified: metadata.modified().ok(),
            inode,
        }
    }

    #[cfg(unix)]
    fn of_raw(stat: &FileStat) -> Self {
        let kind = match stat.st_mode & libc::S_IFMT {
            libc::S_IFDIR => Kind::Folder,
            libc::S_IFREG => Kind::File,
            _ => Kind::Other,
        };
        let modified = u32::try_from(stat.st_mtime_nsec).ok().and_then(|nanos| {
            let seconds = std::time::Duration::from_secs(stat.st_mtime.unsigned_abs());
            let whole = if stat.st_mtime < 0 {
                SystemTime::UNIX_EPOCH.checked_sub(seconds)
            } else {
                SystemTime::UNIX_EPOCH.checked_add(seconds)
            };
            whole?.checked_add(std::time::Duration::from_nanos(u64::from(nanos)))
        });
        Self {
            kind,
            len: u64::try_from(stat.st_size).unwrap_or(0),
            modified,
            inode: stat.st_ino,
        }
    }
}

/// Which folder a handle is open on, to tell it again after opening it anew.
#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Identity {
    device: u64,
    inode: u64,
}

/// Without handles to tell folders apart by, a folder is the one at its path.
#[cfg(not(unix))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Identity;

#[derive(Debug)]
pub(super) struct Directory {
    /// Where it is, for naming and remembering what is in it; never opened again.
    path: PathBuf,
    #[cfg(unix)]
    handle: File,
    identity: Identity,
}

impl Directory {
    /// A side of the view, where the settings put it.
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        #[cfg(unix)]
        {
            let flags = OFlag::O_RDONLY | OFlag::O_CLOEXEC | OFlag::O_DIRECTORY;
            let handle = nix::fcntl::open(path, flags, Mode::empty()).map_err(io::Error::from)?;
            Self::opened(path.to_owned(), File::from(handle))
        }
        #[cfg(not(unix))]
        {
            if !fs::metadata(path)?.is_dir() {
                return Err(io::ErrorKind::NotADirectory.into());
            }
            Ok(Self {
                path: path.to_owned(),
                identity: Identity,
            })
        }
    }

    #[cfg(unix)]
    fn opened(path: PathBuf, handle: File) -> io::Result<Self> {
        use std::os::unix::fs::MetadataExt;
        let metadata = handle.metadata()?;
        if !metadata.is_dir() {
            return Err(io::ErrorKind::NotADirectory.into());
        }
        Ok(Self {
            path,
            handle,
            identity: Identity {
                device: metadata.dev(),
                inode: metadata.ino(),
            },
        })
    }

    pub(super) fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn identity(&self) -> Identity {
        self.identity
    }

    /// The folder `name` right in this one; `None` when it is a link or no folder.
    pub(super) fn directory(&self, name: &str) -> io::Result<Option<Self>> {
        if !is_entry_name(name) {
            return Ok(None);
        }
        let path = self.path.join(name);
        #[cfg(unix)]
        {
            match nix::fcntl::openat(&self.handle, name, READ | OFlag::O_DIRECTORY, Mode::empty()) {
                Ok(handle) => Self::opened(path, File::from(handle)).map(Some),
                Err(Errno::ELOOP | Errno::ENOTDIR | Errno::ENOENT) => Ok(None),
                Err(error) => Err(error.into()),
            }
        }
        #[cfg(not(unix))]
        {
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_dir() => Ok(Some(Self {
                    path,
                    identity: Identity,
                })),
                Ok(_) => Ok(None),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error),
            }
        }
    }

    /// The names in this folder that are text, among its first `max` entries.
    pub(super) fn names(&self, max: usize) -> io::Result<Vec<String>> {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let flags = OFlag::O_RDONLY | OFlag::O_CLOEXEC | OFlag::O_DIRECTORY;
            // A handle of its own, so listing does not move this one's position.
            let mut listing = nix::dir::Dir::openat(&self.handle, ".", flags, Mode::empty())
                .map_err(io::Error::from)?;
            let mut names = Vec::new();
            let mut seen = 0;
            for entry in listing.iter() {
                let entry = entry.map_err(io::Error::from)?;
                let name = entry.file_name().to_bytes();
                if name == b"." || name == b".." {
                    continue;
                }
                if seen == max {
                    break;
                }
                seen += 1;
                if let Some(name) = std::ffi::OsStr::from_bytes(name).to_str() {
                    names.push(name.to_owned());
                }
            }
            Ok(names)
        }
        #[cfg(not(unix))]
        {
            Ok(fs::read_dir(&self.path)?
                .take(max)
                .flatten()
                .filter_map(|entry| entry.file_name().into_string().ok())
                .collect())
        }
    }

    /// The folder itself.
    pub(super) fn stat(&self) -> io::Result<Stat> {
        #[cfg(unix)]
        let metadata = self.handle.metadata()?;
        #[cfg(not(unix))]
        let metadata = fs::symlink_metadata(&self.path)?;
        Ok(Stat::of(&metadata))
    }

    /// The entry `name` right in this folder, its link not followed.
    pub(super) fn stat_of(&self, name: &str) -> io::Result<Stat> {
        if !is_entry_name(name) {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        #[cfg(unix)]
        {
            nix::sys::stat::fstatat(&self.handle, name, AtFlags::AT_SYMLINK_NOFOLLOW)
                .map(|stat| Stat::of_raw(&stat))
                .map_err(io::Error::from)
        }
        #[cfg(not(unix))]
        {
            fs::symlink_metadata(self.path.join(name)).map(|metadata| Stat::of(&metadata))
        }
    }

    /// The plain file `name` right in this folder: never through a link, and never waiting on
    /// a pipe.
    pub(super) fn file(&self, name: &str) -> Option<File> {
        if !is_entry_name(name) {
            return None;
        }
        #[cfg(unix)]
        {
            if self.stat_of(name).ok()?.kind != Kind::File {
                return None;
            }
            let handle = nix::fcntl::openat(&self.handle, name, READ, Mode::empty()).ok()?;
            let file = File::from(handle);
            file.metadata().ok()?.is_file().then_some(file)
        }
        #[cfg(not(unix))]
        {
            open_record(&self.path.join(name))
        }
    }
}

/// A name that stays in its folder.
fn is_entry_name(name: &str) -> bool {
    !(name.is_empty()
        || name == "."
        || name == ".."
        || name.contains('/')
        || (cfg!(windows) && name.contains('\\')))
}

/// A plain file, never through a link, and never waiting on a pipe; by path, for the places
/// that are not read through a [`Directory`].
pub(super) fn open_record(path: &Path) -> Option<File> {
    if !fs::symlink_metadata(path).ok()?.is_file() {
        return None;
    }
    let mut options = fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
    }
    let record = options.open(path).ok()?;
    record.metadata().ok()?.is_file().then_some(record)
}

#[cfg(test)]
#[cfg(unix)]
mod tests {
    use std::io::Read;
    use std::os::unix::fs::symlink;

    use super::*;

    fn read(file: Option<File>) -> Option<String> {
        let mut text = String::new();
        file?.read_to_string(&mut text).unwrap();
        Some(text)
    }

    #[test]
    fn links_are_never_followed() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("root");
        let elsewhere = scratch.path().join("elsewhere");
        fs::create_dir_all(root.join("project")).unwrap();
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(root.join("project/a.jsonl"), "mine").unwrap();
        fs::write(elsewhere.join("a.jsonl"), "not mine").unwrap();
        symlink(&elsewhere, root.join("linked")).unwrap();
        symlink(elsewhere.join("a.jsonl"), root.join("project/b.jsonl")).unwrap();
        nix::unistd::mkfifo(&root.join("project/c.jsonl"), Mode::S_IRUSR | Mode::S_IWUSR).unwrap();

        let root = Directory::open(&root).unwrap();
        let mut names = root.names(10).unwrap();
        names.sort();
        assert_eq!(names, ["linked", "project"]);
        assert!(root.directory("linked").unwrap().is_none(), "a link");
        assert!(root.directory("missing").unwrap().is_none());
        let project = root.directory("project").unwrap().unwrap();
        assert!(project.directory("a.jsonl").unwrap().is_none(), "no folder");
        assert_eq!(project.stat_of("b.jsonl").unwrap().kind, Kind::Other);
        assert_eq!(read(project.file("a.jsonl")).as_deref(), Some("mine"));
        assert!(project.file("b.jsonl").is_none(), "a link");
        assert!(project.file("c.jsonl").is_none(), "a pipe");
        assert!(project.file("../project/a.jsonl").is_none(), "outside");
        assert!(root.directory("..").unwrap().is_none());
        assert_eq!(project.names(2).unwrap().len(), 2, "at most what was asked");
    }

    #[test]
    fn a_folder_swapped_for_a_link_is_still_read_where_it_was_opened() {
        let scratch = tempfile::tempdir().unwrap();
        let root = scratch.path().join("root");
        let elsewhere = scratch.path().join("elsewhere");
        fs::create_dir_all(root.join("project")).unwrap();
        fs::create_dir_all(&elsewhere).unwrap();
        fs::write(root.join("project/a.jsonl"), "mine").unwrap();
        fs::write(elsewhere.join("a.jsonl"), "not mine").unwrap();
        let opened = Directory::open(&root).unwrap();
        let project = opened.directory("project").unwrap().unwrap();

        fs::rename(root.join("project"), scratch.path().join("moved")).unwrap();
        symlink(&elsewhere, root.join("project")).unwrap();
        assert_eq!(read(project.file("a.jsonl")).as_deref(), Some("mine"));
        assert!(opened.directory("project").unwrap().is_none());

        // A real folder put in its place is another one.
        fs::remove_file(root.join("project")).unwrap();
        fs::create_dir(root.join("project")).unwrap();
        let again = opened.directory("project").unwrap().unwrap();
        assert_ne!(again.identity(), project.identity());
    }
}
