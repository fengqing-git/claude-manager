//! `avatar.png` in an account's folder. Blocking.

use std::io::{self, Read, Write};
use std::path::Path;

use tempfile::NamedTempFile;

pub(crate) const FILE_NAME: &str = "avatar.png";
/// A kept avatar is far smaller (an incompressible 512-pixel square is about 1 MiB); anything
/// bigger was not written by this daemon.
pub(crate) const MAX_STORED_BYTES: usize = 2 * 1024 * 1024;
const PNG_SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";

/// Makes the account's folder when it is missing. An existing one is left alone: protecting
/// it again on Windows would also reset what its browser profile inherits.
pub(crate) fn ensure_folder(folder: &Path) -> io::Result<()> {
    match std::fs::symlink_metadata(folder) {
        Ok(_) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            cm_platform::create_private_dir(folder).map_err(io::Error::other)
        }
        Err(error) => Err(error),
    }
}

/// Writes the picture beside its final name in an existing folder; [`publish`] puts it in
/// place, and dropping it leaves the account's picture as it was.
pub(crate) fn stage(folder: &Path, png: &[u8]) -> io::Result<NamedTempFile> {
    let mut staged = tempfile::Builder::new()
        .prefix(".avatar-")
        .suffix(".tmp")
        .tempfile_in(folder)?;
    staged.write_all(png)?;
    staged.as_file().sync_all()?;
    Ok(staged)
}

pub(crate) fn publish(staged: NamedTempFile, folder: &Path) -> io::Result<()> {
    staged
        .persist(folder.join(FILE_NAME))
        .map(drop)
        .map_err(|error| error.error)
}

/// Writes the picture in one step.
pub(crate) fn write(folder: &Path, png: &[u8]) -> io::Result<()> {
    publish(stage(folder, png)?, folder)
}

/// The account's picture; `None` when it has none, or what is there is no picture this
/// daemon could have written.
pub(crate) fn read(folder: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match cm_platform::open_without_links(&folder.join(FILE_NAME)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_STORED_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_STORED_BYTES || !bytes.starts_with(PNG_SIGNATURE) {
        tracing::warn!(
            bytes = bytes.len(),
            "an account's picture is not one this app wrote; it is ignored"
        );
        return Ok(None);
    }
    Ok(Some(bytes))
}

pub(crate) fn remove(folder: &Path) -> io::Result<()> {
    match std::fs::remove_file(folder.join(FILE_NAME)) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &[u8] = b"\x89PNG\r\n\x1a\nrest of a picture";

    #[test]
    fn writes_reads_replaces_and_removes() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("account");
        assert_eq!(read(&folder).unwrap(), None, "a missing folder has none");
        ensure_folder(&folder).unwrap();
        ensure_folder(&folder).unwrap();
        write(&folder, PNG).unwrap();
        assert_eq!(read(&folder).unwrap().as_deref(), Some(PNG));
        let second = [PNG, b"second"].concat();
        write(&folder, &second).unwrap();
        assert_eq!(read(&folder).unwrap(), Some(second));
        remove(&folder).unwrap();
        remove(&folder).unwrap();
        assert_eq!(read(&folder).unwrap(), None);
        let names: Vec<_> = std::fs::read_dir(&folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(names.is_empty(), "no staging files stay: {names:?}");
    }

    #[test]
    fn a_dropped_stage_changes_nothing() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), PNG).unwrap();
        let staged = stage(root.path(), b"\x89PNG\r\n\x1a\nnew").unwrap();
        drop(staged);
        assert_eq!(read(root.path()).unwrap().as_deref(), Some(PNG));
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn ignores_what_it_did_not_write() {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(FILE_NAME), b"GIF89a").unwrap();
        assert_eq!(read(root.path()).unwrap(), None);
        let huge = [PNG, &vec![0; MAX_STORED_BYTES]].concat();
        std::fs::write(root.path().join(FILE_NAME), huge).unwrap();
        assert_eq!(read(root.path()).unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_a_link() {
        let root = tempfile::tempdir().unwrap();
        let elsewhere = root.path().join("elsewhere.png");
        std::fs::write(&elsewhere, PNG).unwrap();
        let folder = root.path().join("account");
        std::fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&elsewhere, folder.join(FILE_NAME)).unwrap();
        assert!(read(&folder).is_err());
    }
}
