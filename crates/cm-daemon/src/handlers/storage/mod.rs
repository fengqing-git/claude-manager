//! Where accounts' Linux disks are and may go (`diskLocation.*`).

use std::sync::Arc;

use cm_model::DiskLocationId;
use cm_proto::{
    ApiError, CheckDiskFolder, DiskFolderCheck, DiskLocations, DiskTarget, RelocateDisks,
    SetDefaultDiskLocation,
};

use super::preferences;
use crate::daemon::Daemon;
use crate::disk_locations;

pub(crate) async fn list(daemon: &Arc<Daemon>) -> Result<DiskLocations, ApiError> {
    disk_locations::list(daemon).await
}

pub(crate) async fn check(
    daemon: &Arc<Daemon>,
    params: CheckDiskFolder,
) -> Result<DiskFolderCheck, ApiError> {
    let folder = disk_locations::check(daemon, params.path).await?;
    // Another computer's, or one from before the settings were reset, is no place known here.
    let existing = folder
        .existing
        .map(DiskLocationId::from)
        .filter(|id| daemon.disk_locations.record(*id).is_some());
    Ok(DiskFolderCheck {
        path: folder.root.display().to_string(),
        available_bytes: folder.available_bytes,
        file_system: folder.file_system,
        is_external: folder.is_external,
        is_encrypted: folder.is_encrypted,
        has_other_users: folder.has_other_users,
        existing,
    })
}

/// Looks at every location again. Accounts whose disks are back show it by themselves.
pub(crate) async fn recheck(daemon: &Arc<Daemon>) -> Result<DiskLocations, ApiError> {
    disk_locations::list(daemon).await
}

pub(crate) async fn set_default(
    daemon: &Arc<Daemon>,
    params: SetDefaultDiskLocation,
) -> Result<DiskLocations, ApiError> {
    let place = match params.to {
        // It is always there; whether a disk fits is seen when it is made.
        DiskTarget::Default => None,
        elsewhere => disk_locations::choose(daemon, elsewhere, 0).await?,
    };
    preferences::record_new_account_disks(daemon, place).await?;
    disk_locations::tell_change(daemon).await
}

pub(crate) async fn relocate(
    daemon: &Arc<Daemon>,
    params: RelocateDisks,
) -> Result<DiskLocations, ApiError> {
    disk_locations::relocate(daemon, params.location, params.path).await?;
    disk_locations::tell_change(daemon).await
}
