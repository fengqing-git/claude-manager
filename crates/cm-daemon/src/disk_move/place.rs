//! The folders of one account in one place: its disk, a copy being made, and where a folder
//! goes to be erased. What touches the disk blocks.

use std::io;
use std::path::{Path, PathBuf};

use cm_instance::{DiskLocation, InstanceDir};
use cm_model::{DiskLocationId, Instance, InstanceId};
use cm_platform::{Paths, PathsError};
use jiff::Timestamp;

use super::files::{NEEDED, flush_folder};
use super::marker::{self, Marker, State};
use crate::daemon::Daemon;
use crate::folder_move::rename_when_free;

#[derive(Debug, Clone)]
pub(super) struct Place {
    account: InstanceId,
    /// `None` is the data folder.
    id: Option<DiskLocationId>,
    dir: InstanceDir,
    trash: PathBuf,
    shown: PathBuf,
}

impl Place {
    /// `id` as the daemon knows it by now: its folder may have got another path.
    pub(super) fn of(daemon: &Daemon, instance: &Instance, id: Option<DiskLocationId>) -> Self {
        let mut there = instance.clone();
        there.disk_location = id;
        let dir = daemon.disk_locations.dir(&there);
        Self::new(instance.id, dir, &daemon.paths)
    }

    pub(super) fn new(account: InstanceId, dir: InstanceDir, paths: &Paths) -> Self {
        let (id, trash, shown) = match dir.location() {
            Some(location) => (
                Some(DiskLocationId::from(location.id)),
                location.root.join(".trash"),
                location.root.clone(),
            ),
            None => (None, paths.trash_dir(), paths.data_dir().to_owned()),
        };
        Self {
            account,
            id,
            dir,
            trash,
            shown,
        }
    }

    pub(super) fn id(&self) -> Option<DiskLocationId> {
        self.id
    }

    pub(super) fn account(&self) -> InstanceId {
        self.account
    }

    /// The place as the account's runtime knows it.
    pub(super) fn location(&self) -> Option<DiskLocation> {
        self.dir.location().cloned()
    }

    /// The place as people know it.
    pub(super) fn shown(&self) -> String {
        self.shown.display().to_string()
    }

    /// The folder of the account's disk, if that is here.
    pub(super) fn home(&self) -> PathBuf {
        self.dir.vm()
    }

    /// What [`Self::home`] is called in a place on another disk.
    pub(super) fn home_name(&self) -> String {
        self.account.to_string()
    }

    /// Where a copy is made before it gets the name [`Self::home`].
    pub(super) fn staging(&self) -> PathBuf {
        match self.dir.location() {
            Some(location) => location.root.join(self.staging_name()),
            None => self.dir.root().join(".moving-vm"),
        }
    }

    /// What [`Self::staging`] is called in a place on another disk.
    pub(super) fn staging_name(&self) -> String {
        format!(".moving-{}", self.account)
    }

    /// The folder [`Self::home`] and [`Self::staging`] are in.
    pub(super) fn parent(&self) -> &Path {
        match self.dir.location() {
            Some(location) => &location.root,
            None => self.dir.root(),
        }
    }

    /// Whether the place is there and is the one the database means.
    pub(super) fn check(&self) -> io::Result<()> {
        match self.dir.location() {
            Some(location) => location.check().map_err(io::Error::other),
            // The account's own folder there only comes with its first start.
            None => std::fs::metadata(&self.shown).map(drop),
        }
    }

    /// Whether Linux can start from the account's disk here. A copy that was never the
    /// account's disk does not count.
    pub(super) fn holds_disk(&self) -> io::Result<()> {
        self.check()?;
        let home = self.home();
        for name in NEEDED {
            let path = home.join(name);
            let metadata = std::fs::symlink_metadata(&path)?;
            if !metadata.is_file() || cm_platform::is_reparse(&metadata) || metadata.len() == 0 {
                return Err(invalid(format!("{} is not whole", path.display())));
            }
        }
        match marker_in(&home)? {
            Some(marker) if marker.state == State::Copying => Err(invalid(format!(
                "{} is only a copy being made",
                home.display()
            ))),
            _ => Ok(()),
        }
    }

    /// Whether the account has a Linux disk; one that never started has none.
    pub(super) fn is_created(&self) -> io::Result<bool> {
        self.dir.record().try_exists()
    }

    /// Whether making the account's Linux broke off here: whatever it made is ours to delete.
    pub(super) fn is_half_made(&self) -> io::Result<bool> {
        self.dir.is_half_made()
    }

    /// Gives `folder`, which is in this place, another name to be erased under. Cut short after
    /// that, a deletion leaves nothing that looks like a disk.
    pub(super) fn discard(&self, folder: &Path) -> io::Result<PathBuf> {
        if !is_folder(folder)? {
            return Err(io::ErrorKind::NotFound.into());
        }
        make_private(&self.trash)?;
        let millis = Timestamp::now().as_millisecond();
        for offset in 0..100 {
            let name = format!("{}-{}", self.account, millis + offset);
            let trashed = self.trash.join(name);
            if !is_taken(&trashed)? {
                rename_when_free(folder, &trashed)?;
                flush_folder(self.parent())?;
                return Ok(trashed);
            }
        }
        Err(io::Error::other("no name is free in the trash"))
    }
}

/// Whether anything is at `path`, be it a link that leads nowhere.
pub(super) fn is_taken(path: &Path) -> io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// Whether a folder is at `path`. A link in its place is an error: it leads who knows where.
pub(super) fn is_folder(path: &Path) -> io::Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_dir() && !cm_platform::is_reparse(&metadata) => Ok(true),
        Ok(_) => Err(invalid(format!("{} is not a folder", path.display()))),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

/// The marker of the folder at `path`, if there is one. One nobody can read says nothing.
pub(super) fn marker_in(path: &Path) -> io::Result<Option<Marker>> {
    if !is_folder(path)? {
        return Ok(None);
    }
    match marker::read(path) {
        Err(error) if error.kind() == io::ErrorKind::InvalidData => Ok(None),
        read => read,
    }
}

/// Makes a folder for the user alone. Fails when anything is there already.
pub(super) fn create_private(folder: &Path) -> io::Result<()> {
    cm_platform::create_private_dir_new(folder).map_err(|error| match error {
        // As it is, so that a full disk is still told apart.
        PathsError::Create { source, .. } => source,
        other => io::Error::other(other),
    })
}

fn make_private(folder: &Path) -> io::Result<()> {
    if !is_folder(folder)?
        && let Err(error) = create_private(folder)
        && !is_folder(folder)?
    {
        return Err(error);
    }
    cm_platform::check_private_directory(folder)
}

fn invalid(message: String) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}
