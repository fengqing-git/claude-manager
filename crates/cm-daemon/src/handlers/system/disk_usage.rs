//! `system.diskUsage`: what the app's data takes on disk, by category and by account.
//!
//! The clone sources (Linux base images) count every block they hold; everything else counts
//! only the blocks it shares with no other file, so an account's Linux disk, a clone of a base
//! image, counts what it changed. Measuring runs on a blocking
//! thread and stops after [`TIME_LIMIT`]; the answer is then partial.
//!
//! Disks kept outside the data folder are measured last, so that a slow disk they are on leaves
//! out nothing else. One that is away makes the answer partial too.

use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_instance::DiskLocation;
use cm_model::{Instance, InstanceId};
use cm_platform::{Count, DiskMeter};
use cm_proto::{AccountDiskUsage, ApiError, DiskUsage};
use cm_store::DiskMoveRecord;

use crate::account_files;
use crate::daemon::Daemon;
use crate::errors::api;

const TIME_LIMIT: Duration = Duration::from_secs(10);
/// How much longer the request waits for a measurement stuck in one slow file system call.
const GRACE: Duration = Duration::from_secs(5);
/// How long a folder for disks gets to show that it is there, while the data folder is measured.
/// One that hangs leaves time for the others.
const PLACE_LIMIT: Duration = Duration::from_secs(5);

pub(crate) async fn disk_usage(daemon: &Daemon) -> Result<DiskUsage, ApiError> {
    let (instances, moves) = daemon
        .store
        .call(|store| Ok((store.list_instances()?, store.disk_moves()?)))
        .await?;
    let places = places(daemon, &instances, &moves);
    let accounts = instances.iter().map(|instance| instance.id).collect();
    let layout = Layout {
        data: daemon.paths.data_dir().to_owned(),
        logs: daemon.paths.log_dir().to_owned(),
    };
    let so_far = Arc::new(Mutex::new(DiskUsage::default()));
    let measuring = measure_all(layout, accounts, places, Arc::clone(&so_far));
    let measured = match tokio::time::timeout(TIME_LIMIT + GRACE, measuring).await {
        Ok(measured) => measured?,
        Err(_) => None,
    };
    if let Some(usage) = measured {
        return Ok(usage);
    }
    // Stuck in one file system call: report what was measured before it.
    tracing::warn!("measuring the disk usage did not finish in time");
    let mut partial = so_far
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone();
    partial.is_partial = true;
    Ok(partial)
}

struct Layout {
    data: PathBuf,
    logs: PathBuf,
}

/// A folder outside the data folder that holds accounts' disks.
struct Place {
    location: DiskLocation,
    /// The names of accounts' folders in it, and whose they are.
    folders: Vec<(InstanceId, String)>,
}

/// Every folder for disks, with the disks of accounts in it and what moves have there of others.
fn places(daemon: &Daemon, instances: &[Instance], moves: &[DiskMoveRecord]) -> Vec<Place> {
    let mut places: Vec<Place> = daemon
        .disk_locations
        .all()
        .into_iter()
        .map(|record| Place {
            location: DiskLocation {
                id: record.id.as_uuid(),
                root: record.path.into(),
                profile: daemon.profile(),
            },
            folders: Vec::new(),
        })
        .collect();
    let disks = instances.iter().filter_map(|instance| {
        let folders = vec![instance.id.to_string()];
        Some((instance.id, (instance.disk_location?, folders)))
    });
    let copies = moves
        .iter()
        .filter_map(|record| Some((record.instance, account_files::other_copy(record)?)));
    for (instance, (location, folders)) in disks.chain(copies) {
        let place = places
            .iter_mut()
            .find(|place| place.location.id == location.as_uuid());
        if let Some(place) = place {
            let folders = folders.into_iter().map(|folder| (instance, folder));
            place.folders.extend(folders);
        }
    }
    places
}

/// `None` when a folder for disks does not let its measuring end.
async fn measure_all(
    layout: Layout,
    accounts: Vec<InstanceId>,
    places: Vec<Place>,
    so_far: Arc<Mutex<DiskUsage>>,
) -> Result<Option<DiskUsage>, ApiError> {
    let data = tokio::task::spawn_blocking({
        let so_far = Arc::clone(&so_far);
        move || measure(&layout, &accounts, TIME_LIMIT, &so_far)
    });
    let (walk, places) = tokio::join!(data, looked_for(places));
    let walk = walk.map_err(api)?;
    if places.is_empty() {
        return Ok(Some(walk.usage));
    }
    // On a thread that may be left behind: a disk that hangs must not keep the daemon from ending.
    Ok(account_files::within_limit(move || walk.with_places(&places, &so_far)).await)
}

/// `places`, each with whether it is there.
async fn looked_for(places: Vec<Place>) -> Vec<(Place, bool)> {
    let looks = places.into_iter().map(|place| async move {
        let look = account_files::check_place(&place.location);
        let is_there = matches!(tokio::time::timeout(PLACE_LIMIT, look).await, Ok(Ok(())));
        (place, is_there)
    });
    futures::future::join_all(looks).await
}

/// Blocking. Everything in the data folder. `so_far` follows along, for an answer that can't wait
/// for the end.
fn measure(
    layout: &Layout,
    accounts: &[InstanceId],
    limit: Duration,
    so_far: &Mutex<DiskUsage>,
) -> Walk {
    let mut walk = Walk {
        meter: DiskMeter::new(limit),
        has_gaps: false,
        usage: DiskUsage {
            accounts: accounts
                .iter()
                .map(|id| AccountDiskUsage {
                    instance: *id,
                    linux: 0,
                })
                .collect(),
            ..DiskUsage::default()
        },
    };
    for (name, path) in walk.children(&layout.data) {
        if path == layout.logs {
            walk.usage.logs += walk.meter.measure(&path, Count::Private);
        } else {
            walk.top_level(&name, &path);
        }
        walk.publish(so_far);
    }
    if !layout.logs.starts_with(&layout.data) {
        walk.usage.logs += walk.meter.measure(&layout.logs, Count::Private);
    }
    walk.finish(so_far);
    walk
}

struct Walk {
    meter: DiskMeter,
    /// A folder could not be listed.
    has_gaps: bool,
    usage: DiskUsage,
}

impl Walk {
    /// Blocking. Adds what is in `places`, each with whether it is there.
    fn with_places(mut self, places: &[(Place, bool)], so_far: &Mutex<DiskUsage>) -> DiskUsage {
        for (place, is_there) in places {
            if *is_there {
                self.place(place);
                self.publish(so_far);
            } else if !place.folders.is_empty() {
                self.has_gaps = true;
            }
        }
        self.finish(so_far);
        self.usage
    }

    fn place(&mut self, place: &Place) {
        let root = &place.location.root;
        for (instance, folder) in &place.folders {
            let bytes = self.meter.measure(&root.join(folder), Count::Private);
            let accounts = &mut self.usage.accounts;
            if let Some(account) = accounts.iter_mut().find(|one| one.instance == *instance) {
                account.linux += bytes;
            }
        }
        self.usage.trash += self.meter.measure(&root.join(".trash"), Count::Private);
    }

    fn finish(&mut self, so_far: &Mutex<DiskUsage>) {
        self.usage.is_partial = self.has_gaps || !self.meter.is_complete();
        self.publish(so_far);
    }

    fn top_level(&mut self, name: &OsString, path: &Path) {
        match name.to_str() {
            Some("components") => {
                for (name, path) in self.children(path) {
                    match name.to_str() {
                        Some("linux") => {
                            self.usage.linux_images += self.meter.measure(&path, Count::Allocated);
                        }
                        _ => self.usage.other += self.meter.measure(&path, Count::Private),
                    }
                }
            }
            Some("downloads") => self.usage.downloads += self.meter.measure(path, Count::Private),
            Some("trash") => self.usage.trash += self.meter.measure(path, Count::Private),
            Some("conversations") => {
                self.usage.conversations += self.meter.measure(path, Count::Private);
            }
            Some("instances") => self.accounts(path),
            _ => self.usage.other += self.meter.measure(path, Count::Private),
        }
    }

    fn accounts(&mut self, instances: &Path) {
        for (name, path) in self.children(instances) {
            let index = name
                .to_str()
                .and_then(|name| name.parse::<InstanceId>().ok())
                .and_then(|id| {
                    self.usage
                        .accounts
                        .iter()
                        .position(|account| account.instance == id)
                });
            let Some(index) = index else {
                self.usage.other += self.meter.measure(&path, Count::Private);
                continue;
            };
            for (_, path) in self.children(&path) {
                self.usage.accounts[index].linux += self.meter.measure(&path, Count::Private);
            }
        }
    }

    /// What is in `folder`, by name. Nothing there is no gap; an unreadable folder is.
    fn children(&mut self, folder: &Path) -> Vec<(OsString, PathBuf)> {
        let entries = match std::fs::read_dir(folder) {
            Ok(entries) => entries,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    self.has_gaps = true;
                }
                return Vec::new();
            }
        };
        let mut children = Vec::new();
        for entry in entries {
            match entry {
                Ok(entry) => children.push((entry.file_name(), entry.path())),
                Err(_) => self.has_gaps = true,
            }
        }
        children.sort();
        children
    }

    fn publish(&self, so_far: &Mutex<DiskUsage>) {
        *so_far.lock().unwrap_or_else(PoisonError::into_inner) = self.usage.clone();
    }
}

#[cfg(test)]
#[path = "disk_usage_tests.rs"]
mod tests;
