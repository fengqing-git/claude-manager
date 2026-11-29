use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use super::{Entry, Kind, MAX_ENTRIES, components, invalid, symlink_refused};

/// A local folder; every component is checked not to be a link or junction before use.
pub(crate) struct Tree {
    root: PathBuf,
}

impl Tree {
    pub(crate) fn open(path: &Path) -> io::Result<Self> {
        if !path.is_absolute() {
            return Err(invalid("the folder must be an absolute path"));
        }
        // No folder on the way may be a link or junction either. Other reparse points there
        // (such as OneDrive's) are ordinary folders to the user.
        for ancestor in path
            .ancestors()
            .skip(1)
            .filter(|ancestor| ancestor.parent().is_some())
        {
            if fs::symlink_metadata(ancestor)?.file_type().is_symlink() {
                return Err(symlink_refused());
            }
        }
        let metadata = fs::symlink_metadata(path)?;
        if !metadata.is_dir() {
            return Err(invalid("not a folder"));
        }
        Ok(Self {
            root: path.to_path_buf(),
        })
    }

    pub(crate) fn walk(&self) -> io::Result<Vec<Entry>> {
        let mut entries = Vec::new();
        let mut pending = vec![String::new()];
        while let Some(prefix) = pending.pop() {
            for item in fs::read_dir(self.root.join(&prefix))? {
                let item = item?;
                let Ok(name) = item.file_name().into_string() else {
                    continue;
                };
                let path = if prefix.is_empty() {
                    name
                } else {
                    format!("{prefix}/{name}")
                };
                let entry = entry_from(path, &item.metadata()?);
                if entry.kind == Kind::Dir {
                    pending.push(entry.path.clone());
                }
                entries.push(entry);
                if entries.len() > MAX_ENTRIES {
                    return Err(invalid("the folder has too many entries"));
                }
            }
        }
        Ok(entries)
    }

    pub(crate) fn lstat(&self, path: &str) -> io::Result<Option<Entry>> {
        let full = match self.checked(path, false) {
            Ok(full) => full,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error),
        };
        match fs::symlink_metadata(&full) {
            Ok(metadata) => Ok(Some(entry_from(path.to_owned(), &metadata))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn open_read(&self, path: &str) -> io::Result<File> {
        let full = self.checked(path, true)?;
        let file = File::open(full)?;
        if !file.metadata()?.is_file() {
            return Err(invalid("not a regular file"));
        }
        Ok(file)
    }

    pub(crate) fn create_dirs(&self, path: &str) -> io::Result<()> {
        let mut current = self.root.clone();
        for part in components(path)? {
            current.push(part);
            match fs::symlink_metadata(&current) {
                Ok(metadata) if metadata.is_dir() && !is_reparse_point(&metadata) => {}
                Ok(_) => return Err(symlink_refused()),
                Err(error) if error.kind() == io::ErrorKind::NotFound => {
                    match fs::create_dir(&current) {
                        Ok(()) => {}
                        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                        Err(error) => return Err(error),
                    }
                }
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    pub(crate) fn create_new(&self, path: &str, _mode: u32) -> io::Result<File> {
        let parts = components(path)?;
        let Some((_, parents)) = parts.split_last() else {
            return Err(invalid("the path names the folder itself"));
        };
        self.create_dirs(&parents.join("/"))?;
        let full = self.checked(path, false)?;
        OpenOptions::new().write(true).create_new(true).open(full)
    }

    pub(crate) fn rename(&self, from: &str, to: &str) -> io::Result<()> {
        fs::rename(self.checked(from, false)?, self.checked(to, false)?)
    }

    pub(crate) fn remove_file(&self, path: &str) -> io::Result<()> {
        fs::remove_file(self.checked(path, false)?)
    }

    pub(crate) fn remove_dir(&self, path: &str) -> io::Result<()> {
        fs::remove_dir(self.checked(path, false)?)
    }

    pub(crate) fn set_mtime(&self, path: &str, mtime: i64) -> io::Result<()> {
        let full = self.checked(path, true)?;
        let time = UNIX_EPOCH + Duration::from_secs(u64::try_from(mtime).unwrap_or(0));
        let file = OpenOptions::new().write(true).open(full)?;
        file.set_times(
            fs::FileTimes::new()
                .set_modified(time)
                .set_accessed(SystemTime::now()),
        )
    }

    pub(crate) fn subtree(&self, path: &str, create: bool) -> io::Result<Tree> {
        if create {
            self.create_dirs(path)?;
        }
        Tree::open(&self.checked(path, true)?)
    }

    pub(crate) fn remove_all(&self, path: &str) -> io::Result<()> {
        let full = self.checked(path, false)?;
        match fs::symlink_metadata(&full) {
            Ok(metadata) if metadata.is_dir() && !is_reparse_point(&metadata) => {
                fs::remove_dir_all(full)
            }
            Ok(_) => fs::remove_file(full),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn remover(&self, path: &str) -> io::Result<Remover> {
        Ok(Remover {
            tree: Tree {
                root: self.root.clone(),
            },
            path: path.to_owned(),
        })
    }

    /// The full path, with every parent checked not to be a link; the last component too
    /// when `last_too`.
    fn checked(&self, path: &str, last_too: bool) -> io::Result<PathBuf> {
        let parts = components(path)?;
        let mut current = self.root.clone();
        for (index, part) in parts.iter().enumerate() {
            current.push(part);
            if index + 1 == parts.len() && !last_too {
                break;
            }
            let metadata = fs::symlink_metadata(&current)?;
            if metadata.file_type().is_symlink() || is_reparse_point(&metadata) {
                return Err(symlink_refused());
            }
        }
        Ok(current)
    }
}

fn is_reparse_point(metadata: &fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
}

fn entry_from(path: String, metadata: &fs::Metadata) -> Entry {
    let kind = if metadata.file_type().is_symlink() || is_reparse_point(metadata) {
        Kind::Symlink
    } else if metadata.is_dir() {
        Kind::Dir
    } else if metadata.is_file() {
        Kind::File
    } else {
        Kind::Other
    };
    let mtime = metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map_or(0, |since| since.as_secs() as i64);
    let mode = match kind {
        Kind::Dir => 0o755,
        _ if metadata.permissions().readonly() => 0o444,
        _ => 0o644,
    };
    Entry {
        path,
        kind,
        size: if kind == Kind::File {
            metadata.len()
        } else {
            0
        },
        mtime,
        mode,
    }
}

pub(crate) struct Remover {
    tree: Tree,
    path: String,
}

impl Remover {
    pub(crate) fn remove(&self) {
        if let Err(error) = self.tree.remove_all(&self.path) {
            tracing::debug!(%error, "could not remove a temporary file");
        }
    }
}
