//! A file of an installed plugin as its signed document lists it, to tell right before its
//! program starts whether something changed it since it was installed.

use std::fs::File;
use std::io::{self, Read};
use std::path::Path;

use sha2::{Digest, Sha256};

use super::install::unpack::hex;

const CHUNK: usize = 256 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SignedFile {
    pub(crate) size: u64,
    /// In lowercase hexadecimal.
    pub(crate) sha256: String,
}

impl SignedFile {
    /// Whether the file at `path` is exactly this one; a link there is an error. Blocks while
    /// it reads all of it.
    pub(crate) fn is_at(&self, path: &Path) -> io::Result<bool> {
        let mut file = open_plain(path)?;
        if file.metadata()?.len() != self.size {
            return Ok(false);
        }
        let mut hasher = Sha256::new();
        let mut chunk = vec![0; CHUNK];
        loop {
            match file.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => hasher.update(&chunk[..read]),
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(hex(&hasher.finalize()) == self.sha256)
    }
}

#[cfg(any(test, all(feature = "fake", unix)))]
impl SignedFile {
    /// The file with these `bytes`.
    pub(crate) fn of(bytes: &[u8]) -> Self {
        Self {
            size: bytes.len() as u64,
            sha256: hex(&Sha256::digest(bytes)),
        }
    }
}

/// Opens a regular file that is not a link.
pub(crate) fn open_plain(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NOFOLLOW);
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        /// `FILE_FLAG_OPEN_REPARSE_POINT`: the link itself, not where it leads.
        const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
        options.custom_flags(OPEN_REPARSE_POINT);
    }
    let file = options.open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || is_link(&metadata) {
        return Err(io::Error::other("not a regular file"));
    }
    Ok(file)
}

pub(crate) fn is_link(metadata: &std::fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        /// `FILE_ATTRIBUTE_REPARSE_POINT`.
        const REPARSE_POINT: u32 = 0x400;
        if metadata.file_attributes() & REPARSE_POINT != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_very_same_bytes_pass() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("helper");
        // More than one chunk.
        let mut bytes = vec![7; CHUNK + 1];
        let file = SignedFile::of(&bytes);
        std::fs::write(&path, &bytes).unwrap();
        assert!(file.is_at(&path).unwrap());

        bytes[CHUNK] = 8;
        std::fs::write(&path, &bytes).unwrap();
        assert!(!file.is_at(&path).unwrap(), "one byte differs");
        bytes.pop();
        std::fs::write(&path, &bytes).unwrap();
        assert!(!file.is_at(&path).unwrap(), "it is shorter");
        std::fs::remove_file(&path).unwrap();
        assert!(file.is_at(&path).is_err(), "it is gone");
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_same_bytes_does_not_pass() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("helper");
        std::fs::write(folder.path().join("elsewhere"), b"program").unwrap();
        std::os::unix::fs::symlink("elsewhere", &path).unwrap();
        assert!(SignedFile::of(b"program").is_at(&path).is_err());
    }
}
