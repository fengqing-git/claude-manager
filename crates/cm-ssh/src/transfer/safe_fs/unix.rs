use std::cell::RefCell;
use std::fs::File;
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Component, Path};

use nix::errno::Errno;
use nix::fcntl::{AtFlags, OFlag, openat};
use nix::sys::stat::{FileStat, Mode, SFlag, UtimensatFlags, fstatat, mkdirat, utimensat};
use nix::sys::time::TimeSpec;
use nix::unistd::{UnlinkatFlags, unlinkat};

use super::{Entry, Kind, MAX_ENTRIES, components, invalid, symlink_refused};

const DIRECTORY: OFlag = OFlag::O_RDONLY
    .union(OFlag::O_DIRECTORY)
    .union(OFlag::O_NOFOLLOW)
    .union(OFlag::O_CLOEXEC);

/// A local folder opened once; every later step is relative to it.
pub(crate) struct Tree {
    root: OwnedFd,
    /// The directory last used, as most operations stay in one folder.
    last: RefCell<Option<(String, std::sync::Arc<OwnedFd>)>>,
}

impl Tree {
    /// Opens `path`, an absolute path with no link in any component, one directory at a time
    /// from `/`: a folder Linux swaps for a link after the daemon checked the path is refused
    /// instead of followed.
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        let refused = |errno: Errno| {
            if errno == Errno::ELOOP || errno == Errno::ENOTDIR {
                symlink_refused()
            } else {
                io::Error::from(errno)
            }
        };
        if !path.is_absolute() {
            return Err(invalid("the folder must be an absolute path"));
        }
        let mut root = nix::fcntl::open("/", DIRECTORY, Mode::empty()).map_err(refused)?;
        for component in path.components() {
            match component {
                Component::RootDir => {}
                Component::Normal(name) => {
                    root = openat(&root, name, DIRECTORY, Mode::empty()).map_err(refused)?;
                }
                _ => return Err(invalid("the folder path must not contain . or ..")),
            }
        }
        Ok(Self {
            root,
            last: RefCell::new(None),
        })
    }

    pub(crate) fn walk(&self) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        let mut pending = vec![(String::new(), self.root.try_clone()?)];
        while let Some((prefix, fd)) = pending.pop() {
            let mut dir = nix::dir::Dir::from_fd(fd.try_clone()?)?;
            for item in dir.iter() {
                let item = item?;
                let name = item.file_name().to_bytes();
                if name == b"." || name == b".." {
                    continue;
                }
                let Ok(name) = std::str::from_utf8(name) else {
                    tracing::debug!("skipping a file name that is not UTF-8");
                    continue;
                };
                let stat = fstatat(&fd, name, AtFlags::AT_SYMLINK_NOFOLLOW)?;
                let path = if prefix.is_empty() {
                    name.to_owned()
                } else {
                    format!("{prefix}/{name}")
                };
                let entry = entry_from(path, &stat);
                if entry.kind == Kind::Dir {
                    let child = openat(&fd, name, DIRECTORY, Mode::empty())?;
                    pending.push((entry.path.clone(), child));
                }
                entries.push(entry);
                if entries.len() > MAX_ENTRIES {
                    return Err(invalid("the folder has too many entries"));
                }
            }
        }
        Ok(entries)
    }

    /// `None` when nothing exists there; a link is reported, never followed.
    pub(crate) fn lstat(&self, path: &str) -> io::Result<Option<Entry>> {
        let parts = components(path)?;
        let Some((name, parents)) = parts.split_last() else {
            let stat = nix::sys::stat::fstat(&self.root)?;
            return Ok(Some(entry_from(String::new(), &stat)));
        };
        let dir = match self.dir(parents, false) {
            Ok(dir) => dir,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        match fstatat(dir.as_ref(), *name, AtFlags::AT_SYMLINK_NOFOLLOW) {
            Ok(stat) => Ok(Some(entry_from(path.to_owned(), &stat))),
            Err(Errno::ENOENT) => Ok(None),
            Err(errno) => Err(errno.into()),
        }
    }

    pub(crate) fn open_read(&self, path: &str) -> io::Result<File> {
        let (dir, name) = self.parent(path, false)?;
        let flags = OFlag::O_RDONLY | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
        let fd = openat(dir.as_ref(), name.as_str(), flags, Mode::empty()).map_err(link_error)?;
        let file = File::from(fd);
        if !file.metadata()?.is_file() {
            return Err(invalid("not a regular file"));
        }
        Ok(file)
    }

    pub(crate) fn create_dirs(&self, path: &str) -> io::Result<()> {
        let parts = components(path)?;
        self.dir(&parts, true).map(drop)
    }

    /// Creates a file that did not exist (never replaces or follows anything).
    pub(crate) fn create_new(&self, path: &str, mode: u32) -> io::Result<File> {
        let (dir, name) = self.parent(path, true)?;
        let flags =
            OFlag::O_WRONLY | OFlag::O_CREAT | OFlag::O_EXCL | OFlag::O_NOFOLLOW | OFlag::O_CLOEXEC;
        let mode = Mode::from_bits_truncate((mode & 0o777) as _);
        let fd = openat(dir.as_ref(), name.as_str(), flags, mode)?;
        Ok(File::from(fd))
    }

    pub(crate) fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        let (from_dir, from_name) = self.parent(from, false)?;
        let (to_dir, to_name) = self.parent(to, false)?;
        nix::fcntl::renameat(
            from_dir.as_ref(),
            from_name.as_str(),
            to_dir.as_ref(),
            to_name.as_str(),
        )?;
        Ok(())
    }

    pub(crate) fn remove_file(&self, path: &str) -> io::Result<()> {
        let (dir, name) = self.parent(path, false)?;
        unlinkat(dir.as_ref(), name.as_str(), UnlinkatFlags::NoRemoveDir)?;
        Ok(())
    }

    pub(crate) fn remove_dir(&self, path: &str) -> io::Result<()> {
        let (dir, name) = self.parent(path, false)?;
        unlinkat(dir.as_ref(), name.as_str(), UnlinkatFlags::RemoveDir)?;
        Ok(())
    }

    pub(crate) fn set_mtime(&self, path: &str, mtime: i64) -> io::Result<()> {
        let parts = components(path)?;
        let time = TimeSpec::new(mtime as _, 0);
        let Some((name, parents)) = parts.split_last() else {
            return Ok(());
        };
        let dir = self.dir(parents, false)?;
        utimensat(
            dir.as_ref(),
            *name,
            &time,
            &time,
            UtimensatFlags::NoFollowSymlink,
        )?;
        Ok(())
    }

    /// The folder at `path` (created when asked) as a tree of its own.
    pub(crate) fn subtree(&self, path: &str, create: bool) -> io::Result<Tree> {
        let parts = components(path)?;
        Ok(Tree {
            root: self.dir(&parts, create)?.try_clone()?,
            last: RefCell::new(None),
        })
    }

    /// Removes a file, or a folder with everything in it, without following links.
    pub(crate) fn remove_all(&self, path: &str) -> io::Result<()> {
        match self.lstat(path)? {
            None => Ok(()),
            Some(entry) if entry.kind == Kind::Dir => {
                let parts = components(path)?;
                let inner = Tree {
                    root: self.dir(&parts, false)?.try_clone()?,
                    last: RefCell::new(None),
                };
                let mut entries = inner.walk()?;
                entries.sort_by(|a, b| b.path.cmp(&a.path));
                for entry in entries {
                    if entry.kind == Kind::Dir {
                        inner.remove_dir(&entry.path)?;
                    } else {
                        inner.remove_file(&entry.path)?;
                    }
                }
                drop(inner);
                *self.last.borrow_mut() = None;
                self.remove_dir(path)
            }
            Some(_) => self.remove_file(path),
        }
    }

    /// Something that removes `path` later, from any thread (used to clean up after a
    /// cancelled transfer).
    pub(crate) fn remover(&self, path: &str) -> io::Result<Remover> {
        let (dir, name) = self.parent(path, false)?;
        Ok(Remover {
            dir: dir.try_clone()?,
            name,
        })
    }

    fn parent(&self, path: &str, create: bool) -> io::Result<(std::sync::Arc<OwnedFd>, String)> {
        let parts = components(path)?;
        let Some((name, parents)) = parts.split_last() else {
            return Err(invalid("the path names the folder itself"));
        };
        Ok((self.dir(parents, create)?, (*name).to_owned()))
    }

    /// The directory at `parts`, created when asked; never through a link.
    fn dir(&self, parts: &[&str], create: bool) -> io::Result<std::sync::Arc<OwnedFd>> {
        let key = parts.join("/");
        if let Some((cached, fd)) = self.last.borrow().as_ref()
            && *cached == key
        {
            return Ok(std::sync::Arc::clone(fd));
        }
        let mut current = self.root.try_clone()?;
        for part in parts {
            current = match openat(&current, *part, DIRECTORY, Mode::empty()) {
                Ok(fd) => fd,
                Err(Errno::ENOENT) if create => {
                    match mkdirat(&current, *part, Mode::from_bits_truncate(0o755)) {
                        Ok(()) | Err(Errno::EEXIST) => {}
                        Err(errno) => return Err(errno.into()),
                    }
                    openat(&current, *part, DIRECTORY, Mode::empty()).map_err(link_error)?
                }
                Err(errno) => return Err(link_error(errno)),
            };
        }
        let fd = std::sync::Arc::new(current);
        *self.last.borrow_mut() = Some((key, std::sync::Arc::clone(&fd)));
        Ok(fd)
    }
}

fn link_error(errno: Errno) -> io::Error {
    match errno {
        Errno::ELOOP | Errno::ENOTDIR => symlink_refused(),
        other => other.into(),
    }
}

fn entry_from(path: String, stat: &FileStat) -> Entry {
    let format = SFlag::from_bits_truncate(stat.st_mode & SFlag::S_IFMT.bits());
    let kind = match format {
        SFlag::S_IFREG => Kind::File,
        SFlag::S_IFDIR => Kind::Dir,
        SFlag::S_IFLNK => Kind::Symlink,
        _ => Kind::Other,
    };
    Entry {
        path,
        kind,
        size: u64::try_from(stat.st_size).unwrap_or(0),
        mtime: stat.st_mtime,
        mode: u32::from(stat.st_mode) & 0o7777,
    }
}

pub(crate) struct Remover {
    dir: OwnedFd,
    name: String,
}

impl Remover {
    pub(crate) fn remove(&self) {
        let tree = Tree {
            root: match self.dir.try_clone() {
                Ok(fd) => fd,
                Err(_) => return,
            },
            last: RefCell::new(None),
        };
        if let Err(error) = tree.remove_all(&self.name) {
            tracing::debug!(%error, "could not remove a temporary file");
        }
    }
}
