//! `wallpaper.jpg` in the data folder. Blocking.

use std::io::{self, Read, Write};
use std::path::Path;

use tempfile::NamedTempFile;

pub(crate) const FILE_NAME: &str = "wallpaper.jpg";
/// The daemon keeps its wallpaper below this, so its base64 still fits in one protocol frame
/// with room to spare; anything bigger was not written by this daemon.
pub(crate) const MAX_STORED_BYTES: usize = 9 * 1024 * 1024;
const JPEG_START: &[u8] = &[0xff, 0xd8, 0xff];

/// Writes the picture beside its final name; [`publish`] puts it in place, and dropping it
/// leaves the wallpaper as it was.
pub(crate) fn stage(folder: &Path, jpeg: &[u8]) -> io::Result<NamedTempFile> {
    let mut staged = tempfile::Builder::new()
        .prefix(".wallpaper-")
        .suffix(".tmp")
        .tempfile_in(folder)?;
    staged.write_all(jpeg)?;
    staged.as_file().sync_all()?;
    Ok(staged)
}

pub(crate) fn publish(staged: NamedTempFile, folder: &Path) -> io::Result<()> {
    staged
        .persist(folder.join(FILE_NAME))
        .map(drop)
        .map_err(|error| error.error)
}

/// The wallpaper; `None` when there is none, or what is there is no picture this daemon could
/// have written.
pub(crate) fn read(folder: &Path) -> io::Result<Option<Vec<u8>>> {
    let file = match cm_platform::open_without_links(&folder.join(FILE_NAME)) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_STORED_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_STORED_BYTES || !bytes.starts_with(JPEG_START) {
        tracing::warn!(
            bytes = bytes.len(),
            "the wallpaper is not one this app wrote; it is ignored"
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

    const JPEG: &[u8] = b"\xff\xd8\xff\xe0rest of a picture";

    fn write(folder: &Path, jpeg: &[u8]) {
        publish(stage(folder, jpeg).unwrap(), folder).unwrap();
    }

    #[test]
    fn writes_reads_replaces_and_removes() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path();
        assert_eq!(read(folder).unwrap(), None);
        write(folder, JPEG);
        assert_eq!(read(folder).unwrap().as_deref(), Some(JPEG));
        let second = [JPEG, b"second"].concat();
        write(folder, &second);
        assert_eq!(read(folder).unwrap(), Some(second));
        remove(folder).unwrap();
        remove(folder).unwrap();
        assert_eq!(read(folder).unwrap(), None);
        let names: Vec<_> = std::fs::read_dir(folder)
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .collect();
        assert!(names.is_empty(), "no staging files stay: {names:?}");
    }

    #[test]
    fn a_dropped_stage_changes_nothing() {
        let root = tempfile::tempdir().unwrap();
        write(root.path(), JPEG);
        let staged = stage(root.path(), b"\xff\xd8\xffnew").unwrap();
        drop(staged);
        assert_eq!(read(root.path()).unwrap().as_deref(), Some(JPEG));
        assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 1);
    }

    #[test]
    fn ignores_what_it_did_not_write() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join(FILE_NAME);
        std::fs::write(&path, b"\x89PNG\r\n\x1a\n").unwrap();
        assert_eq!(read(root.path()).unwrap(), None);
        std::fs::write(&path, b"").unwrap();
        assert_eq!(read(root.path()).unwrap(), None);
        let huge = [JPEG, &vec![0; MAX_STORED_BYTES]].concat();
        std::fs::write(&path, huge).unwrap();
        assert_eq!(read(root.path()).unwrap(), None);
        let largest = [JPEG, &vec![0; MAX_STORED_BYTES - JPEG.len()]].concat();
        std::fs::write(&path, &largest).unwrap();
        assert_eq!(read(root.path()).unwrap(), Some(largest));
    }

    #[cfg(unix)]
    #[test]
    fn never_follows_a_link() {
        let root = tempfile::tempdir().unwrap();
        let elsewhere = root.path().join("elsewhere.jpg");
        std::fs::write(&elsewhere, JPEG).unwrap();
        let folder = root.path().join("data");
        std::fs::create_dir(&folder).unwrap();
        std::os::unix::fs::symlink(&elsewhere, folder.join(FILE_NAME)).unwrap();
        assert!(read(&folder).is_err());
    }
}
