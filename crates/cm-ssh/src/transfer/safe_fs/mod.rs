//! Reading and writing a local folder without ever following a symbolic link, even one
//! the account's Linux swaps in while we work (shared folders are writable from there).
//! On Unix every step is relative to an open directory (`openat` with `O_NOFOLLOW`); on
//! Windows each component is checked before use.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::io;

#[cfg(unix)]
pub(crate) use self::unix::{Remover, Tree};
#[cfg(windows)]
pub(crate) use self::windows::{Remover, Tree};

/// Removes a temporary file or folder when dropped, unless disarmed first.
pub(crate) struct Cleanup(Option<Remover>);

impl Cleanup {
    pub(crate) fn new(remover: Remover) -> Self {
        Self(Some(remover))
    }

    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Some(remover) = self.0.take() {
            remover.remove();
        }
    }
}

/// Longest single name and whole relative path we create or read.
pub(crate) const MAX_NAME: usize = 255;
pub(crate) const MAX_PATH: usize = 4096;
/// Most entries one walk returns.
pub(crate) const MAX_ENTRIES: usize = 2_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    File,
    Dir,
    Symlink,
    Other,
}

/// One entry of a walk, relative to the root (`'/'`-separated).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) path: String,
    pub(crate) kind: Kind,
    pub(crate) size: u64,
    /// Seconds since the epoch.
    pub(crate) mtime: i64,
    pub(crate) mode: u32,
}

/// Splits a relative path into checked components: no empty, `.` or `..` parts, no NUL,
/// bounded lengths (and on Windows no `\`, `:` or drive prefixes).
pub(crate) fn components(path: &str) -> io::Result<Vec<&str>> {
    if path.len() > MAX_PATH {
        return Err(invalid("the path is too long"));
    }
    let mut parts = Vec::new();
    for part in path.split('/') {
        if part.is_empty() || part == "." {
            continue;
        }
        if part == ".." {
            return Err(invalid("the path leaves its folder"));
        }
        if part.len() > MAX_NAME || part.contains('\0') {
            return Err(invalid("the path has an invalid name"));
        }
        if cfg!(windows) && part.contains(['\\', ':']) {
            return Err(invalid("the path has an invalid name"));
        }
        parts.push(part);
    }
    Ok(parts)
}

pub(crate) fn invalid(detail: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, detail.to_owned())
}

pub(crate) fn symlink_refused() -> io::Error {
    io::Error::new(
        io::ErrorKind::InvalidInput,
        "refusing to follow a symbolic link",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn components_refuse_escapes_and_skip_dots() {
        assert_eq!(components("a/./b//c").unwrap(), ["a", "b", "c"]);
        assert_eq!(components("").unwrap(), Vec::<&str>::new());
        assert!(components("a/../b").is_err());
        assert!(components("..").is_err());
        assert!(components("a\0b").is_err());
        assert!(components(&"x".repeat(256)).is_err());
    }

    #[test]
    fn writes_and_reads_inside_the_root() {
        let dir = tempfile::tempdir().unwrap();
        let tree = Tree::open(dir.path()).unwrap();
        tree.create_dirs("a/b").unwrap();
        let mut file = tree.create_new("a/b/f.txt", 0o640).unwrap();
        std::io::Write::write_all(&mut file, b"hello").unwrap();
        drop(file);
        tree.set_mtime("a/b/f.txt", 1_000_000).unwrap();
        let entry = tree.lstat("a/b/f.txt").unwrap().unwrap();
        assert_eq!(
            (entry.kind, entry.size, entry.mtime),
            (Kind::File, 5, 1_000_000)
        );
        let mut read = String::new();
        std::io::Read::read_to_string(&mut tree.open_read("a/b/f.txt").unwrap(), &mut read)
            .unwrap();
        assert_eq!(read, "hello");
        tree.rename("a/b/f.txt", "a/g.txt").unwrap();
        let mut paths: Vec<_> = tree
            .walk()
            .unwrap()
            .into_iter()
            .map(|entry| entry.path)
            .collect();
        paths.sort();
        assert_eq!(paths, ["a", "a/b", "a/g.txt"]);
        assert!(
            tree.create_new("a/g.txt", 0o600).is_err(),
            "never overwrites"
        );
        tree.remove_file("a/g.txt").unwrap();
        tree.remove_dir("a/b").unwrap();
        assert!(tree.lstat("a/b").unwrap().is_none());
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_symlinks() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::write(outside.path().join("secret"), b"secret").unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("link")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("secret"), dir.path().join("file")).unwrap();
        let tree = Tree::open(dir.path()).unwrap();
        assert!(tree.create_dirs("link/x").is_err());
        assert!(tree.create_new("link/new", 0o600).is_err());
        assert!(tree.open_read("file").is_err());
        assert!(tree.open_read("link/secret").is_err());
        assert!(tree.create_new("file", 0o600).is_err());
        assert!(!outside.path().join("new").exists());
        let kinds: Vec<_> = tree
            .walk()
            .unwrap()
            .into_iter()
            .map(|entry| entry.kind)
            .collect();
        assert_eq!(kinds, [Kind::Symlink, Kind::Symlink]);
        assert!(
            Tree::open(&dir.path().join("link")).is_err(),
            "the root is not a link"
        );
    }
}
