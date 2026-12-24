//! Whether accounts' disks can be reached, kept up to date: every location is looked at once
//! when the daemon starts, and one that is away every few seconds until it is back. A disk that
//! is there is left alone, so that it can sleep, until the system says that it is gone or that
//! another one is in its place. Accounts show why their disk is away, and it goes by itself once
//! the disk is back.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cm_model::DiskLocationId;
use cm_proto::{ApiError, DiskLocations, Event, InstanceState};

use super::look::{Missing, START_LIMIT, are_only_gone};
use super::places;
use crate::daemon::Daemon;
use crate::disk_move;

/// How long one of the repeated looks waits before the next one may start. A look that takes
/// longer goes on, and its answer counts.
const AGAIN_LIMIT: Duration = Duration::from_secs(5);

/// What clients know of every place.
#[derive(Debug)]
pub(super) struct Told {
    places: DiskLocations,
    since: Instant,
}

impl Told {
    /// Clients know `places` from now on, unless they were told of newer ones after someone
    /// asked for these at `asked`.
    fn keep(told: &mut Option<Self>, places: DiskLocations, asked: Instant) {
        if told.as_ref().is_none_or(|told| told.since <= asked) {
            *told = Some(Self {
                places,
                since: asked,
            });
        }
    }
}

/// Starts looking, every `every` at what is away and at what has gone since, until the daemon
/// stops.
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
        tokio::select! {
            () = again.shutdown.cancelled() => {}
            () = keep_looking(&again.disk_locations, every) => {}
        }
    });
    let telling = Arc::clone(daemon);
    tokio::spawn(async move {
        let mut before = Missing::new();
        loop {
            tokio::select! {
                () = telling.shutdown.cancelled() => break,
                changed = missing.changed() => if changed.is_err() {
                    break;
                },
            }
            let now = missing.borrow_and_update().clone();
            if are_only_gone(&before, &now) {
                tell_gone(&telling).await;
            } else {
                // One that is back may have been at another computer.
                disk_move::look_again(&telling);
                tell(&telling).await;
            }
            before = now;
        }
    });
}

/// Looks every `every` at what is away and at what has gone since. Does not end.
pub(super) async fn keep_looking(locations: &super::DiskLocations, every: Duration) {
    let mut tick = tokio::time::interval(every);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        tick.tick().await;
        locations.look_again(AGAIN_LIMIT).await;
    }
}

/// Has every account show whether its disk can be reached, by where the database says it is, and
/// tells clients of all places. An account on its way to another place is left to the move.
pub(crate) async fn tell(daemon: &Arc<Daemon>) {
    let mut told = daemon.disk_locations.telling.lock().await;
    show(daemon).await;
    if let Err(error) = publish(daemon, &mut told).await {
        tracing::warn!(code = %error.code, "could not show where accounts' disks are");
    }
}

/// [`tell`], when locations only went away. The other places are told as clients know them:
/// measuring them again would wake their disks.
async fn tell_gone(daemon: &Daemon) {
    let mut told = daemon.disk_locations.telling.lock().await;
    show(daemon).await;
    let Some(told) = told.as_mut() else {
        // No client knows the places yet.
        return;
    };
    note_missing(daemon, &mut told.places);
    daemon
        .events
        .publish(Event::DiskLocationsChanged(Box::new(told.places.clone())));
}

/// Every place, after a look at each location, for who asks.
pub(crate) async fn list(daemon: &Arc<Daemon>) -> Result<DiskLocations, ApiError> {
    let asked = Instant::now();
    let mut places = places::list(daemon).await?;
    let mut told = daemon.disk_locations.telling.lock().await;
    // One may have gone while the others were measured.
    note_missing(daemon, &mut places);
    Told::keep(&mut told, places.clone(), asked);
    Ok(places)
}

/// Every place after a change to one, which all clients hear of too.
pub(crate) async fn tell_change(daemon: &Arc<Daemon>) -> Result<DiskLocations, ApiError> {
    places::look(daemon).await;
    let mut told = daemon.disk_locations.telling.lock().await;
    publish(daemon, &mut told).await
}

/// Measures every place. Only for who holds `DiskLocations::telling`.
async fn publish(daemon: &Daemon, told: &mut Option<Told>) -> Result<DiskLocations, ApiError> {
    let places = places::view(daemon).await?;
    Told::keep(told, places.clone(), Instant::now());
    daemon
        .events
        .publish(Event::DiskLocationsChanged(Box::new(places.clone())));
    Ok(places)
}

/// Has `places` say what is away, as last seen.
fn note_missing(daemon: &Daemon, places: &mut DiskLocations) {
    for place in &mut places.locations {
        place.missing = place
            .id
            .and_then(|id| daemon.disk_locations.missing_place(id));
        if place.missing.is_some() {
            place.available_bytes = None;
            for account in &mut place.accounts {
                account.bytes = None;
                account.needed_bytes = None;
            }
        }
    }
}

async fn show(daemon: &Daemon) {
    let instances = match daemon.store.call(|store| store.list_instances()).await {
        Ok(instances) => instances,
        Err(error) => {
            tracing::warn!(code = %error.code, "could not show whose disks are away");
            return;
        }
    };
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

#[cfg(test)]
mod tests {
    use cm_proto::DiskPlaceView;

    use super::*;

    /// Told apart by where new accounts go.
    fn places(new_accounts: Option<DiskLocationId>) -> DiskLocations {
        DiskLocations {
            default: DiskPlaceView {
                id: None,
                path: "/data".to_owned(),
                available_bytes: None,
                accounts: Vec::new(),
                missing: None,
            },
            locations: Vec::new(),
            new_accounts,
        }
    }

    #[test]
    fn a_late_answer_does_not_replace_what_clients_were_told_since() {
        let (older, newer) = (places(None), places(Some(DiskLocationId::generate())));
        let asked = Instant::now();
        let mut told = None;
        Told::keep(&mut told, newer.clone(), asked + Duration::from_secs(1));
        Told::keep(&mut told, older.clone(), asked);
        assert_eq!(told.as_ref().unwrap().places, newer);
        Told::keep(&mut told, older.clone(), asked + Duration::from_secs(2));
        assert_eq!(told.unwrap().places, older);
    }
}
