//! Unpacking an untrusted tar stream into a local folder: no absolute paths, no `..`, no
//! links or special files, never through an existing link, bounded entry counts. Files
//! appear complete or not at all (a replaced file goes through a temporary name).

use std::io::{self, Read, Write};
use std::sync::atomic::Ordering;

use tar::EntryType;

use crate::error::Error;
use crate::transfer::Progress;
use crate::transfer::local_io::temp_name;
use crate::transfer::safe_fs::{Kind, MAX_ENTRIES, Tree, components};

const COPY_BUFFER: usize = 256 * 1024;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Unpacked {
    pub(crate) files: u64,
    pub(crate) directories: u64,
    pub(crate) bytes: u64,
    /// Links and special files left out.
    pub(crate) skipped: u64,
}

pub(crate) fn unpack(
    tree: &Tree,
    reader: impl Read,
    progress: &Progress,
) -> Result<Unpacked, Error> {
    let mut archive = tar::Archive::new(reader);
    let mut unpacked = Unpacked::default();
    let mut directories = Vec::new();
    let mut count = 0usize;
    for entry in archive.entries()? {
        let mut entry = entry?;
        count += 1;
        if count > MAX_ENTRIES {
            return Err(Error::invalid_data("the archive has too many entries"));
        }
        let path = checked_path(&entry.path_bytes())?;
        let kind = entry.header().entry_type();
        let mode = entry.header().mode().unwrap_or(0o644) & 0o777;
        let mtime = entry.header().mtime().unwrap_or(0);
        if path.is_empty() {
            // "./" itself: nothing to create.
            continue;
        }
        match kind {
            EntryType::Directory => {
                tree.create_dirs(&path)?;
                directories.push((path, mtime));
                unpacked.directories += 1;
            }
            EntryType::Regular | EntryType::Continuous => {
                let size = entry.size();
                let written = write_file(tree, &path, &mut entry, size, (mode, mtime), progress)?;
                unpacked.files += 1;
                unpacked.bytes += written;
                progress.files.fetch_add(1, Ordering::Relaxed);
            }
            EntryType::XGlobalHeader | EntryType::XHeader | EntryType::GNULongName => {}
            _ => {
                unpacked.skipped += 1;
                tracing::debug!("leaving a link or special file in the archive out");
            }
        }
    }
    // Folder times last: writing files into them changed their times.
    for (path, mtime) in directories.iter().rev() {
        let _ = tree.set_mtime(path, i64::try_from(*mtime).unwrap_or(0));
    }
    Ok(unpacked)
}

/// The entry's path as checked relative components joined by `/`.
fn checked_path(raw: &[u8]) -> Result<String, Error> {
    let Ok(text) = std::str::from_utf8(raw) else {
        return Err(Error::invalid_data(
            "the archive has a name that is not UTF-8",
        ));
    };
    if text.starts_with('/') || text.starts_with('\\') || text.contains(":\\") {
        return Err(Error::invalid_data("the archive has an absolute path"));
    }
    let parts = components(text)
        .map_err(|_| Error::invalid_data("the archive has a path outside its folder"))?;
    Ok(parts.join("/"))
}

fn write_file(
    tree: &Tree,
    path: &str,
    data: &mut impl Read,
    size: u64,
    (mode, mtime): (u32, u64),
    progress: &Progress,
) -> Result<u64, Error> {
    let existing = tree.lstat(path)?;
    if existing
        .as_ref()
        .is_some_and(|entry| entry.kind == Kind::Dir)
    {
        return Err(Error::Io(io::Error::new(
            io::ErrorKind::AlreadyExists,
            format!("{path} is a folder"),
        )));
    }
    // A new file is created in place; an existing one (or a link there) is replaced by
    // renaming a finished temporary file over it.
    let target = match existing {
        None => path.to_owned(),
        Some(_) => match path.rsplit_once('/') {
            Some((parent, name)) => format!("{parent}/{}", temp_name(name)),
            None => temp_name(path),
        },
    };
    let mut file = tree.create_new(&target, 0o600)?;
    let result = (|| -> io::Result<u64> {
        let mut buffer = vec![0u8; COPY_BUFFER];
        let mut written = 0u64;
        loop {
            let read = data.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            file.write_all(&buffer[..read])?;
            written += read as u64;
            progress.bytes.fetch_add(read as u64, Ordering::Relaxed);
        }
        if written != size {
            return Err(io::Error::new(
                io::ErrorKind::UnexpectedEof,
                "the archive ended in the middle of a file",
            ));
        }
        set_mode(&file, if mode == 0 { 0o644 } else { mode })?;
        let time = std::time::UNIX_EPOCH + std::time::Duration::from_secs(mtime);
        file.set_times(std::fs::FileTimes::new().set_modified(time))?;
        Ok(written)
    })();
    drop(file);
    let finished = result.and_then(|written| {
        if target != path {
            tree.rename(&target, path)?;
        }
        Ok(written)
    });
    match finished {
        Ok(written) => Ok(written),
        Err(error) => {
            let _ = tree.remove_file(&target);
            Err(error.into())
        }
    }
}

#[cfg(unix)]
fn set_mode(file: &std::fs::File, mode: u32) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    file.set_permissions(std::fs::Permissions::from_mode(mode))
}

#[cfg(windows)]
fn set_mode(file: &std::fs::File, mode: u32) -> io::Result<()> {
    let mut permissions = file.metadata()?.permissions();
    permissions.set_readonly(mode & 0o200 == 0);
    file.set_permissions(permissions)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive(build: impl FnOnce(&mut tar::Builder<Vec<u8>>)) -> Vec<u8> {
        let mut builder = tar::Builder::new(Vec::new());
        build(&mut builder);
        builder.into_inner().unwrap()
    }

    fn file_header(size: u64) -> tar::Header {
        let mut header = tar::Header::new_gnu();
        header.set_size(size);
        header.set_mode(0o640);
        header.set_mtime(1_600_000_000);
        header.set_entry_type(EntryType::Regular);
        header
    }

    /// Writes a raw header with any name, bypassing the tar crate's own path checks.
    fn raw_entry(name: &[u8], kind: EntryType, data: &[u8]) -> Vec<u8> {
        let mut header = tar::Header::new_old();
        header.as_old_mut().name[..name.len()].copy_from_slice(name);
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_entry_type(kind);
        header.set_cksum();
        let mut bytes = header.as_bytes().to_vec();
        bytes.extend_from_slice(data);
        bytes.resize(bytes.len().div_ceil(512) * 512, 0);
        bytes.extend_from_slice(&[0u8; 1024]);
        bytes
    }

    #[test]
    fn unpacks_files_and_folders_with_mode_and_time() {
        let bytes = archive(|builder| {
            let mut dir = tar::Header::new_gnu();
            dir.set_entry_type(EntryType::Directory);
            dir.set_mode(0o755);
            dir.set_size(0);
            builder.append_data(&mut dir, "d", io::empty()).unwrap();
            builder
                .append_data(&mut file_header(5), "d/f.txt", &b"hello"[..])
                .unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let tree = Tree::open(&dir.path().canonicalize().unwrap()).unwrap();
        let unpacked = unpack(&tree, &bytes[..], &Progress::default()).unwrap();
        assert_eq!(
            (unpacked.files, unpacked.directories, unpacked.bytes),
            (1, 1, 5)
        );
        assert_eq!(std::fs::read(dir.path().join("d/f.txt")).unwrap(), b"hello");
        let entry = tree.lstat("d/f.txt").unwrap().unwrap();
        assert_eq!(entry.mtime, 1_600_000_000);
        #[cfg(unix)]
        assert_eq!(entry.mode & 0o777, 0o640);
    }

    #[test]
    fn replaces_existing_files_through_a_temporary_name() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("f"), b"old").unwrap();
        let bytes = archive(|builder| {
            builder
                .append_data(&mut file_header(3), "f", &b"new"[..])
                .unwrap();
        });
        let tree = Tree::open(&dir.path().canonicalize().unwrap()).unwrap();
        unpack(&tree, &bytes[..], &Progress::default()).unwrap();
        assert_eq!(std::fs::read(dir.path().join("f")).unwrap(), b"new");
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
    }

    #[test]
    fn refuses_paths_that_escape() {
        for name in [&b"../evil"[..], b"/etc/evil", b"a/../../evil"] {
            let dir = tempfile::tempdir().unwrap();
            let tree = Tree::open(&dir.path().canonicalize().unwrap()).unwrap();
            let bytes = raw_entry(name, EntryType::Regular, b"x");
            assert!(
                unpack(&tree, &bytes[..], &Progress::default()).is_err(),
                "{name:?}"
            );
            assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
        }
    }

    #[test]
    fn leaves_links_and_devices_out() {
        let dir = tempfile::tempdir().unwrap();
        let tree = Tree::open(&dir.path().canonicalize().unwrap()).unwrap();
        let mut bytes = raw_entry(b"link", EntryType::Symlink, b"");
        bytes.truncate(bytes.len() - 1024);
        bytes.extend(raw_entry(b"dev", EntryType::Char, b""));
        let unpacked = unpack(&tree, &bytes[..], &Progress::default()).unwrap();
        assert_eq!(unpacked.skipped, 2);
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_destination_with_a_link_anywhere_in_its_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::fs::create_dir(outside.path().join("inner")).unwrap();
        std::os::unix::fs::symlink(outside.path(), root.join("swapped")).unwrap();
        assert!(Tree::open(&root.join("swapped/inner")).is_err());
        assert!(Tree::open(&root.join("swapped")).is_err());
        assert!(Tree::open(std::path::Path::new("relative/folder")).is_err());
        std::fs::create_dir(root.join("real")).unwrap();
        assert!(Tree::open(&root.join("real")).is_ok());
    }

    #[cfg(unix)]
    #[test]
    fn never_writes_through_an_existing_link() {
        let dir = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), dir.path().join("d")).unwrap();
        std::os::unix::fs::symlink(outside.path().join("t"), dir.path().join("f")).unwrap();
        let tree = Tree::open(&dir.path().canonicalize().unwrap()).unwrap();
        let bytes = archive(|builder| {
            builder
                .append_data(&mut file_header(1), "d/x", &b"x"[..])
                .unwrap();
        });
        assert!(unpack(&tree, &bytes[..], &Progress::default()).is_err());
        let bytes = archive(|builder| {
            builder
                .append_data(&mut file_header(1), "f", &b"x"[..])
                .unwrap();
        });
        unpack(&tree, &bytes[..], &Progress::default()).unwrap();
        assert!(
            !outside.path().join("t").exists(),
            "the link was replaced, not followed"
        );
        assert_eq!(std::fs::read(dir.path().join("f")).unwrap(), b"x");
        assert_eq!(std::fs::read_dir(outside.path()).unwrap().count(), 0);
    }

    #[test]
    fn a_truncated_archive_leaves_no_partial_file() {
        let bytes = archive(|builder| {
            builder
                .append_data(&mut file_header(100_000), "big", &vec![7u8; 100_000][..])
                .unwrap();
        });
        let dir = tempfile::tempdir().unwrap();
        let tree = Tree::open(&dir.path().canonicalize().unwrap()).unwrap();
        assert!(unpack(&tree, &bytes[..50_000], &Progress::default()).is_err());
        assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
    }
}
