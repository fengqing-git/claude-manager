//! Whether accounts' disks can be reached, kept up to date: every location is looked at once
//! when the daemon starts, and one that is away every few seconds until it is back. A disk that
//! is there is left alone, so that it can sleep. Accounts show why their disk is away, and it
//! goes by itself once the disk is back.

use std::sync::Arc;
use std::time::Duration;

use cm_model::DiskLocationId;
use cm_proto::{ApiError, DiskLocations, Event, InstanceState};

use super::look::{Missing, START_LIMIT};
use super::places;
use crate::daemon::Daemon;
use crate::disk_move;

/// How long one of the repeated looks waits before the next one may start. A look that takes
/// longer goes on, and its answer counts.
const AGAIN_LIMIT: Duration = Duration::from_secs(5);

/// Starts looking, every `every` at what is away, until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>, every: Duration) {
    let mut missing = daemon.disk_locations.missing();
    let first = Arc::clone(daemon);
    tokio::spawn(async move {
        let locations = &first.disk_locations;
        tokio::select! {
            () = first.shutdown.cancelled() => {}
            () = locations.look_at(locations.ids(), START_LIMIT) => {}
        }
    });
    let again = Arc::clone(daemon);
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(every);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        let locations = &again.disk_locations;
        loop {
            tokio::select! {
                () = again.shutdown.cancelled() => break,
                () = async {
                    tick.tick().await;
                    locations.look_at(locations.missing_ids(), AGAIN_LIMIT).await;
                } => {}
            }
        }
    });
    let telling = Arc::clone(daemon);
    tokio::spawn(async move {
        loop {
            tokio::select! {
                () = telling.shutdown.cancelled() => break,
                changed = missing.changed() => if changed.is_err() {
                    break;
                },
            }
            // One that is back may have been at another computer.
            disk_move::look_again(&telling);
            tell(&telling).await;
        }
    });
}

/// Has every account show whether its disk can be reached, by where the database says it is, and
/// tells clients of all places. An account on its way to another place is left to the move.
pub(crate) async fn tell(daemon: &Arc<Daemon>) {
    let _one = daemon.disk_locations.telling.lock().await;
    if let Err(error) = show(daemon).await {
        tracing::warn!(code = %error.code, "could not show whose disks are away");
    }
    if let Err(error) = publish(daemon).await {
        tracing::warn!(code = %error.code, "could not show where accounts' disks are");
    }
}

/// Every place after a change to one, which all clients hear of too.
pub(crate) async fn tell_change(daemon: &Arc<Daemon>) -> Result<DiskLocations, ApiError> {
    places::look(daemon).await;
    let _one = daemon.disk_locations.telling.lock().await;
    publish(daemon).await
}

/// Only for who holds `DiskLocations::telling`.
async fn publish(daemon: &Daemon) -> Result<DiskLocations, ApiError> {
    let places = places::view(daemon).await?;
    daemon
        .events
        .publish(Event::DiskLocationsChanged(Box::new(places.clone())));
    Ok(places)
}

async fn show(daemon: &Daemon) -> Result<(), ApiError> {
    let instances = daemon.store.call(|store| store.list_instances()).await?;
    for instance in instances {
        let Some(handle) = daemon.instances.get(instance.id) else {
            continue;
        };
        let is_moving =
            handle.with_status(|status| matches!(status.state, InstanceState::Moving { .. }));
        if !is_moving {
            handle.set_disk_missing(daemon.disk_locations.missing_of(&instance));
        }
    }
    Ok(())
}

/// Waits until the location `id` can be reached; `false` when it is no longer known.
pub(crate) async fn until_back(daemon: &Arc<Daemon>, id: DiskLocationId) -> bool {
    let locations = &daemon.disk_locations;
    // From here on it is looked at again and again if it is away.
    if let Err(error) = locations.look(id, START_LIMIT).await {
        tracing::warn!(code = %error.code, "could not look for a disk that was away");
    }
    let is_back = |missing: &Missing| missing.get(&id).is_none_or(|gaps| gaps.place.is_none());
    let mut missing = locations.missing();
    let is_seen = missing.wait_for(is_back).await.is_ok();
    is_seen && locations.record(id).is_some()
}
