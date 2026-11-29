//! Debian packages that ship with the app (git, ncurses-term and what the base images lack
//! for them), so first-time setup does not depend on Debian's mirrors being fast through the
//! account's proxy. See docs/instance.md, 〈首次佈建〉.
//!
//! Each file is checked against the lock compiled into this build when it is found and again,
//! byte for byte, each time it is sent to Linux, where `sha256sum` checks it once more before
//! apt installs it without downloading anything.

mod lock;
pub(crate) mod scripts;
pub(crate) mod step;

use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sha2::{Digest, Sha256};

use self::lock::{Lock, Pin};

#[derive(Debug, thiserror::Error)]
pub enum PackagesError {
    #[error("the pinned package list is not valid JSON")]
    LockFormat(#[source] serde_json::Error),
    #[error("invalid pinned package list: {0}")]
    Lock(String),
    #[error("{0} is not one of the pinned packages")]
    NotPinned(String),
    #[error("{0} is missing")]
    Missing(PathBuf),
    #[error("{0} differs from its pin")]
    Mismatch(PathBuf),
    #[error("I/O error while reading {path}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

/// The packages found next to the app, checked against this build's pins.
#[derive(Clone)]
pub struct OfflinePackages {
    lock: Arc<Lock>,
    /// One per pin, in the lock's order.
    paths: Arc<[PathBuf]>,
}

impl std::fmt::Debug for OfflinePackages {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("OfflinePackages")
            .field("packages", &self.paths.len())
            .finish_non_exhaustive()
    }
}

impl OfflinePackages {
    /// Every pinned package in `directory` (the app's `linux-packages` resources, or the
    /// fetch script's cache in a development build). Blocks.
    pub fn in_directory(directory: &Path) -> Result<Self, PackagesError> {
        Self::locate(Lock::compiled()?, directory)
    }

    /// Files listed by a signed inventory (Windows), with the hashes it signed: together they
    /// must be exactly the pinned packages, and each hash must be the pinned one. Blocks.
    pub fn from_files(files: &[(PathBuf, [u8; 32])]) -> Result<Self, PackagesError> {
        let lock = Lock::compiled()?;
        let mut paths = vec![None; lock.packages.len()];
        for (path, sha256) in files {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("");
            let index = lock
                .packages
                .iter()
                .position(|pin| pin.file == name)
                .ok_or_else(|| PackagesError::NotPinned(name.to_owned()))?;
            if lock.packages[index].sha256 != *sha256 || paths[index].is_some() {
                return Err(PackagesError::Mismatch(path.clone()));
            }
            check_size(path, &lock.packages[index])?;
            paths[index] = Some(path.clone());
        }
        let paths = paths
            .into_iter()
            .zip(&lock.packages)
            .map(|(path, pin)| path.ok_or_else(|| PackagesError::Missing(PathBuf::from(&pin.file))))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            lock: Arc::new(lock),
            paths: paths.into(),
        })
    }

    /// Like [`in_directory`](Self::in_directory) with another lock, for tests.
    #[cfg(any(test, feature = "test-util"))]
    pub fn with_lock(lock_json: &str, arch: &str, directory: &Path) -> Result<Self, PackagesError> {
        Self::locate(Lock::parse(lock_json, arch)?, directory)
    }

    fn locate(lock: Lock, directory: &Path) -> Result<Self, PackagesError> {
        let paths = lock
            .packages
            .iter()
            .map(|pin| {
                let path = directory.join(&pin.file);
                check_size(&path, pin).map(|()| path)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self {
            lock: Arc::new(lock),
            paths: paths.into(),
        })
    }

    pub(crate) fn requested(&self) -> &[String] {
        &self.lock.requested
    }

    pub(crate) fn pins(&self) -> &[Pin] {
        &self.lock.packages
    }

    /// Reads every file, checks it against its pin, and packs them into one uncompressed
    /// tar archive for the install script's stdin. Blocks.
    pub(crate) fn archive(&self) -> Result<Vec<u8>, PackagesError> {
        let total: u64 = self.lock.packages.iter().map(|pin| pin.size + 512).sum();
        let mut archive = tar::Builder::new(Vec::with_capacity(
            usize::try_from(total).unwrap_or(0) + 1024,
        ));
        for (pin, path) in self.lock.packages.iter().zip(self.paths.iter()) {
            let bytes = read_pinned(path, pin)?;
            let mut header = tar::Header::new_ustar();
            header.set_size(pin.size);
            header.set_mode(0o644);
            header.set_mtime(0);
            header.set_uid(0);
            header.set_gid(0);
            header.set_entry_type(tar::EntryType::Regular);
            archive
                .append_data(&mut header, &pin.file, bytes.as_slice())
                .map_err(io_error(path))?;
        }
        archive.into_inner().map_err(io_error(Path::new("archive")))
    }
}

fn check_size(path: &Path, pin: &Pin) -> Result<(), PackagesError> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() && metadata.len() == pin.size => Ok(()),
        Ok(_) => Err(PackagesError::Mismatch(path.to_owned())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(PackagesError::Missing(path.to_owned()))
        }
        Err(source) => Err(PackagesError::Io {
            path: path.to_owned(),
            source,
        }),
    }
}

/// The whole file, only if it is exactly the pinned bytes.
fn read_pinned(path: &Path, pin: &Pin) -> Result<Vec<u8>, PackagesError> {
    check_size(path, pin)?;
    let file = File::open(path).map_err(io_error(path))?;
    let mut bytes = Vec::with_capacity(usize::try_from(pin.size).unwrap_or(0));
    file.take(pin.size + 1)
        .read_to_end(&mut bytes)
        .map_err(io_error(path))?;
    if bytes.len() as u64 != pin.size || <[u8; 32]>::from(Sha256::digest(&bytes)) != pin.sha256 {
        return Err(PackagesError::Mismatch(path.to_owned()));
    }
    Ok(bytes)
}

fn io_error(path: &Path) -> impl FnOnce(std::io::Error) -> PackagesError + '_ {
    move |source| PackagesError::Io {
        path: path.to_owned(),
        source,
    }
}

/// A lock and matching fake package files, for tests of the offline install.
#[cfg(any(test, feature = "test-util"))]
pub mod fixture {
    use std::path::Path;

    use sha2::{Digest, Sha256};

    use super::OfflinePackages;

    /// Writes three small `.deb` stand-ins into `directory` and returns packages over them.
    pub fn write(directory: &Path) -> OfflinePackages {
        let files = [
            ("git", "1:2.47.3-0+deb13u1", "arm64"),
            ("git-man", "1:2.47.3-0+deb13u1", "all"),
            ("ncurses-term", "6.5+20250216-2", "all"),
        ];
        let mut packages = Vec::new();
        for (package, version, architecture) in files {
            let file = format!(
                "{package}_{}_{architecture}.deb",
                version.split_once(':').map_or(version, |(_, rest)| rest)
            );
            let bytes = format!("!<arch>\n{package} {version}\n").into_bytes();
            std::fs::write(directory.join(&file), &bytes).expect("writing a fixture package");
            packages.push(serde_json::json!({
                "package": package,
                "version": version,
                "architecture": architecture,
                "file": file,
                "size": bytes.len(),
                "sha256": Sha256::digest(&bytes)
                    .iter()
                    .map(|byte| format!("{byte:02x}"))
                    .collect::<String>(),
            }));
        }
        let lock = serde_json::json!({
            "version": 1,
            "arch": "arm64",
            "requested": ["git", "ncurses-term"],
            "packages": packages,
        });
        OfflinePackages::with_lock(&lock.to_string(), "arm64", directory)
            .expect("the fixture lock is valid")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_holds_exactly_the_pinned_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let packages = fixture::write(directory.path());
        let archive = packages.archive().unwrap();
        let mut reader = tar::Archive::new(archive.as_slice());
        let mut names = Vec::new();
        for entry in reader.entries().unwrap() {
            let mut entry = entry.unwrap();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).unwrap();
            assert!(bytes.starts_with(b"!<arch>\n"));
            assert_eq!(entry.header().mode().unwrap(), 0o644);
            names.push(entry.path().unwrap().display().to_string());
        }
        assert_eq!(
            names,
            [
                "git_2.47.3-0+deb13u1_arm64.deb",
                "git-man_2.47.3-0+deb13u1_all.deb",
                "ncurses-term_6.5+20250216-2_all.deb"
            ]
        );
    }

    #[test]
    fn a_changed_or_missing_file_is_refused() {
        let directory = tempfile::tempdir().unwrap();
        let packages = fixture::write(directory.path());
        let git = directory.path().join("git_2.47.3-0+deb13u1_arm64.deb");
        // Same size, different bytes: only the hash can tell.
        let mut bytes = std::fs::read(&git).unwrap();
        bytes[9] ^= 1;
        std::fs::write(&git, &bytes).unwrap();
        assert!(matches!(
            packages.archive(),
            Err(PackagesError::Mismatch(_))
        ));
        std::fs::remove_file(&git).unwrap();
        assert!(matches!(packages.archive(), Err(PackagesError::Missing(_))));
        assert!(matches!(
            OfflinePackages::in_directory(directory.path()),
            Err(PackagesError::Missing(_))
        ));
    }

    #[test]
    fn signed_inventories_must_list_exactly_the_pins() {
        let lock = Lock::compiled().unwrap();
        let directory = tempfile::tempdir().unwrap();
        // Sizes match but the inventory's hash for one file is not the pinned one.
        let mut files = Vec::new();
        for pin in &lock.packages {
            let path = directory.path().join(&pin.file);
            std::fs::write(&path, vec![0; usize::try_from(pin.size).unwrap()]).unwrap();
            files.push((path, pin.sha256));
        }
        assert!(OfflinePackages::from_files(&files).is_ok());
        let mut wrong = files.clone();
        wrong[0].1[0] ^= 1;
        assert!(matches!(
            OfflinePackages::from_files(&wrong),
            Err(PackagesError::Mismatch(_))
        ));
        assert!(matches!(
            OfflinePackages::from_files(&files[1..]),
            Err(PackagesError::Missing(_))
        ));
        let mut extra = files.clone();
        extra.push((directory.path().join("evil_1.0_all.deb"), [0; 32]));
        assert!(matches!(
            OfflinePackages::from_files(&extra),
            Err(PackagesError::NotPinned(_))
        ));
        // The zero-filled files are not the pinned bytes, so nothing would be sent.
        let packages = OfflinePackages::from_files(&files).unwrap();
        assert!(matches!(
            packages.archive(),
            Err(PackagesError::Mismatch(_))
        ));
    }
}
