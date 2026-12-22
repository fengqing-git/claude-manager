//! A folder on another disk that holds accounts' Linux disks: the one the user chose, with a
//! `location.json` that says which it is and one folder per account, named by its id.
//!
//! When that folder is away, or another one is there, whatever needs the disk fails. Making the
//! folder again or using the data folder instead would give the account a new, empty disk.

use std::io;
use std::path::PathBuf;

use cm_model::Profile;
use uuid::Uuid;

use crate::error::{InstanceError, Result};
use crate::instance_dir::InstanceDir;
use crate::runtime::Inner;

/// Where an account's Linux disk is when it is not in the data folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskLocation {
    /// The id its `location.json` holds.
    pub id: Uuid,
    /// The folder made for the disks, not the one the user picked for it.
    pub root: PathBuf,
    pub profile: Profile,
}

impl DiskLocation {
    /// Blocks. Whether the folder is there and is still the one the user chose.
    pub fn check(&self) -> Result<()> {
        if !self.root.is_absolute() {
            return Err(self.missing(io::ErrorKind::InvalidFilename.into()));
        }
        let found =
            cm_platform::read_disk_location(&self.root).map_err(|source| self.missing(source))?;
        if found.id != self.id || found.profile != self.profile {
            return Err(self.missing(io::Error::new(
                io::ErrorKind::InvalidData,
                "another folder for Linux disks is there",
            )));
        }
        Ok(())
    }

    pub(crate) fn missing(&self, source: io::Error) -> InstanceError {
        InstanceError::DiskLocationMissing {
            root: self.root.clone(),
            source,
        }
    }
}

/// Runs [`InstanceDir::check_location`] off the async threads.
pub(crate) async fn check(dir: InstanceDir) -> Result<()> {
    if dir.location().is_none() {
        return Ok(());
    }
    tokio::task::spawn_blocking(move || dir.check_location())
        .await
        .map_err(InstanceError::join(
            "checking the folder with the Linux disk",
        ))?
}

/// Points a stopped account at another place for its disk; no file moves.
pub(crate) async fn change(inner: &Inner, location: Option<DiskLocation>) -> Result<()> {
    if inner.dir().location() == location.as_ref() {
        return Ok(());
    }
    let busy = InstanceError::Busy("stop Linux before changing where its disk is");
    if !inner.state.borrow().is_startable() {
        return Err(busy);
    }
    // An export and the clean-up after a stop hold it while Linux already counts as stopped.
    let _lifecycle = inner.lifecycle.lock().await;
    let mut is_changed = false;
    // Inside the state's lock: a boot or a creation leaves "stopped" under it before it looks
    // for the disk, so it works in one place from beginning to end.
    inner.state.send_if_modified(|state| {
        if state.is_startable() {
            let mut dir = inner.dir.lock();
            *dir = dir.clone().at(location);
            is_changed = true;
        }
        false
    });
    if is_changed { Ok(()) } else { Err(busy) }
}

#[cfg(test)]
#[path = "disk_location_tests.rs"]
mod tests;
