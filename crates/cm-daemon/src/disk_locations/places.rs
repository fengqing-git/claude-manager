//! The places accounts' disks are in, as clients see them: the data folder and every location,
//! with what each account takes there and what another disk needs for it.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_instance::InstanceDir;
use cm_model::{DiskLocationId, Instance, InstanceId};
use cm_platform::{Count, DISK_SPARE_BYTES, DiskMeter, volume_info};
use cm_proto::{ApiError, DiskLocations, DiskPlaceAccount, DiskPlaceView};
use futures::future::join_all;

use super::look::within;
use crate::daemon::Daemon;
use crate::disk_move;

/// How long someone who looks at the places waits for a disk that does not answer.
const LOOK_LIMIT: Duration = Duration::from_secs(10);
/// How long measuring one place may take. What is not known by then is left out.
const MEASURE_LIMIT: Duration = Duration::from_secs(10);
/// How much longer the answer waits for a measurement stuck in one slow file system call.
const GRACE: Duration = Duration::from_secs(2);

/// Every place, after a look at each location.
pub(crate) async fn list(daemon: &Arc<Daemon>) -> Result<DiskLocations, ApiError> {
    look(daemon).await;
    disk_move::look_again(daemon);
    view(daemon).await
}

/// Looks at each location, for someone who waits for the places.
pub(super) async fn look(daemon: &Daemon) {
    let locations = &daemon.disk_locations;
    locations.look_at(locations.ids(), LOOK_LIMIT).await;
}

/// Every place, by what was last seen of each location.
pub(super) async fn view(daemon: &Daemon) -> Result<DiskLocations, ApiError> {
    let instances = daemon.store.call(|store| store.list_instances()).await?;
    let own = place(daemon, None, daemon.paths.data_dir().to_owned(), &instances);
    let locations = daemon.disk_locations.all();
    let elsewhere = locations
        .into_iter()
        .map(|location| place(daemon, Some(location.id), location.path.into(), &instances));
    let (default, locations) = tokio::join!(own, join_all(elsewhere));
    Ok(DiskLocations {
        default,
        locations,
        new_accounts: daemon.preferences.borrow().new_account_disk_location,
    })
}

async fn place(
    daemon: &Daemon,
    id: Option<DiskLocationId>,
    path: PathBuf,
    instances: &[Instance],
) -> DiskPlaceView {
    let missing = id.and_then(|id| daemon.disk_locations.missing_place(id));
    let accounts: Vec<(InstanceId, InstanceDir)> = instances
        .iter()
        .filter(|instance| instance.disk_location == id)
        .map(|instance| (instance.id, daemon.disk_locations.dir(instance)))
        .collect();
    let unmeasured: Vec<DiskPlaceAccount> = accounts
        .iter()
        .map(|(instance, _)| DiskPlaceAccount {
            instance: *instance,
            bytes: None,
            needed_bytes: None,
        })
        .collect();
    let root = path.clone();
    let (available_bytes, accounts) = if missing.is_some() {
        (None, unmeasured)
    } else {
        within(MEASURE_LIMIT + GRACE, move || measure(&root, &accounts))
            .await
            .unwrap_or_else(|error| {
                tracing::warn!(folder = %path.display(), %error, "could not measure the folder with accounts' disks");
                (None, unmeasured)
            })
    };
    DiskPlaceView {
        id,
        path: path.display().to_string(),
        available_bytes,
        accounts,
        missing,
    }
}

/// Blocking: the free space on the disk of `root`, and what each account takes there.
fn measure(
    root: &Path,
    accounts: &[(InstanceId, InstanceDir)],
) -> (Option<u64>, Vec<DiskPlaceAccount>) {
    let available = volume_info(root).ok().map(|volume| volume.available_bytes);
    let deadline = Instant::now() + MEASURE_LIMIT;
    let size = |path: &Path, count: Count| {
        let mut meter = DiskMeter::new(deadline.saturating_duration_since(Instant::now()));
        let bytes = meter.measure(path, count);
        meter.is_complete().then_some(bytes)
    };
    let accounts = accounts
        .iter()
        .map(|(instance, dir)| {
            let disk = dir.vm();
            // In the data folder the account's keys and records count too, as in
            // `system.diskUsage`.
            let taken = match dir.location() {
                Some(_) => size(&disk, Count::Private),
                None => size(dir.root(), Count::Private),
            };
            DiskPlaceAccount {
                instance: *instance,
                bytes: taken,
                // Elsewhere nothing is shared with a base image.
                needed_bytes: size(&disk, Count::Allocated)
                    .map(|bytes| bytes.saturating_add(DISK_SPARE_BYTES)),
            }
        })
        .collect();
    (available, accounts)
}
