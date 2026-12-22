//! Where an account's files are: `instances/<id>/{instance.json, vm/, keys/}`. When its disk is
//! in a folder the user chose elsewhere, `vm/` is `<root>/<id>/` there and the rest stays.
//!
//! Everything here that touches the disk blocks.

#[cfg(unix)]
use std::fs::DirBuilder;
use std::io;
#[cfg(unix)]
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use cm_platform::PathsError;
use uuid::Uuid;

use crate::disk_location::DiskLocation;
use crate::error::{InstanceError, Result};

#[derive(Debug, Clone)]
pub struct InstanceDir {
    id: Uuid,
    root: PathBuf,
    location: Option<DiskLocation>,
}

impl InstanceDir {
    /// Everything in the data folder, until [`InstanceDir::at`] says otherwise.
    pub fn new(instances: &Path, id: Uuid) -> Self {
        Self {
            id,
            root: instances.join(id.to_string()),
            location: None,
        }
    }

    /// The same account with its disk in `location`, or in the data folder for `None`.
    #[must_use]
    pub fn at(self, location: Option<DiskLocation>) -> Self {
        Self { location, ..self }
    }

    /// The account's own folder, always in the data folder.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn location(&self) -> Option<&DiskLocation> {
        self.location.as_ref()
    }

    /// Disk, seed and the helper's state (EFI variables, logs, lock).
    pub fn vm(&self) -> PathBuf {
        match &self.location {
            Some(location) => location.root.join(self.id.to_string()),
            None => self.root.join("vm"),
        }
    }

    pub fn keys(&self) -> PathBuf {
        self.root.join("keys")
    }

    pub fn disk(&self) -> PathBuf {
        self.vm().join("disk.img")
    }

    pub fn seed(&self) -> PathBuf {
        self.vm().join("seed.img")
    }

    pub fn uefi_variables(&self) -> PathBuf {
        self.vm().join("uefi-vars.fd")
    }

    pub fn record(&self) -> PathBuf {
        self.root.join("instance.json")
    }

    /// Fails with `DiskLocationMissing` when the location is away or another one, or when a
    /// created account's disk is not in it. An account in the data folder has nothing to check.
    pub fn check_location(&self) -> Result<()> {
        let Some(location) = &self.location else {
            return Ok(());
        };
        location.check()?;
        let is_created = self
            .record()
            .try_exists()
            .map_err(InstanceError::io("looking for the account record"))?;
        if is_created {
            for file in [self.disk(), self.seed()] {
                check_regular_file(&file).map_err(|source| location.missing(source))?;
            }
        }
        Ok(())
    }

    /// Whether this computer made the account's Linux, or was making it with its disk going here.
    /// Without that a folder of the same name in a location belongs to another computer that uses
    /// the location too.
    pub fn is_made_here(&self) -> Result<bool> {
        let look = || Ok::<_, io::Error>(self.record().try_exists()? || self.is_half_made()?);
        look().map_err(InstanceError::io("looking for the account record"))
    }

    /// Whether making the account's Linux broke off with its disk going here: then whatever is at
    /// [`InstanceDir::vm`] is ours to delete, although no record says so.
    pub fn is_half_made(&self) -> io::Result<bool> {
        if self.record().try_exists()? {
            return Ok(false);
        }
        match std::fs::read(self.creating_marker()) {
            Ok(text) => Ok(text == self.creating_marker_text().as_bytes()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(error) => Err(error),
        }
    }

    /// Present while `create` runs: proves a folder without a record is ours to discard.
    pub(crate) fn creating_marker(&self) -> PathBuf {
        self.root.join(".creating")
    }

    /// What that marker says: the location the disk is being made in, nothing for the data
    /// folder.
    pub(crate) fn creating_marker_text(&self) -> String {
        self.location
            .as_ref()
            .map_or_else(String::new, |location| location.id.to_string())
    }

    /// Everything `create` writes, the marker last so it is removed last.
    pub(crate) fn own_entries(&self) -> [PathBuf; 5] {
        [
            self.vm(),
            self.keys(),
            self.record().with_extension("json.tmp"),
            self.record(),
            self.creating_marker(),
        ]
    }

    /// In a location only the account's folder is made: the location has to be there already.
    pub(crate) fn create_private_dirs(&self) -> Result<()> {
        create_private_dir(&self.root)?;
        if self.location.is_some() {
            create_only_private_dir(&self.vm())
        } else {
            create_private_dir(&self.vm())
        }
    }
}

fn create_private_dir(directory: &Path) -> Result<()> {
    #[cfg(unix)]
    let created = DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory);
    #[cfg(windows)]
    let created = cm_platform::create_private_dir(directory).map_err(io::Error::other);
    created.map_err(InstanceError::io("creating the account directory"))
}

/// Makes no missing parent, and refuses a folder that exists.
fn create_only_private_dir(directory: &Path) -> Result<()> {
    let created = cm_platform::create_private_dir_new(directory).map_err(|error| match error {
        // As it is, so that a full disk is still told apart.
        PathsError::Create { source, .. } => source,
        other => io::Error::other(other),
    });
    created.map_err(InstanceError::io("creating the Linux disk's directory"))
}

fn check_regular_file(path: &Path) -> io::Result<()> {
    let metadata = std::fs::symlink_metadata(path).map_err(|error| match error.kind() {
        // The bare error does not say which of the two is gone.
        io::ErrorKind::NotFound => {
            io::Error::new(error.kind(), format!("{} is gone", path.display()))
        }
        _ => error,
    })?;
    if !metadata.is_file() || cm_platform::is_reparse(&metadata) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a regular file", path.display()),
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "instance_dir_tests.rs"]
mod tests;
