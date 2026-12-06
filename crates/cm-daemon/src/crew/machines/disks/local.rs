//! This computer's volumes: those holding the project's folders first, then the startup disk and
//! the others mounted here that work can be written to (external disks, network shares). Reading
//! one may wait on another computer: each is read on its own and waited for a little, and one
//! that does not answer is not asked again until it did.

use std::collections::HashSet;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_platform::VolumeInfo;
use cm_proto::CrewDisk;

use super::low::is_low;

/// How long one volume's numbers are waited for.
const READ_TIMEOUT: Duration = Duration::from_secs(2);

/// The paths whose reading has not come back.
#[derive(Default, Clone)]
pub(super) struct Pending(Arc<Mutex<HashSet<PathBuf>>>);

impl Pending {
    fn lock(&self) -> MutexGuard<'_, HashSet<PathBuf>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `read(path)` on a blocking thread, waited for a little; none when it fails, takes too long,
    /// or an earlier reading of the path has not come back yet.
    async fn read<T: Send + 'static>(
        &self,
        path: PathBuf,
        read: fn(&Path) -> io::Result<T>,
    ) -> Option<T> {
        if !self.lock().insert(path.clone()) {
            return None;
        }
        let reading = Reading {
            pending: self.clone(),
            path,
        };
        let task = tokio::task::spawn_blocking(move || read(&reading.path));
        tokio::time::timeout(READ_TIMEOUT, task)
            .await
            .ok()?
            .ok()?
            .ok()
    }
}

/// Lets go of its path once its reading is over, however it ended.
struct Reading {
    pending: Pending,
    path: PathBuf,
}

impl Drop for Reading {
    fn drop(&mut self) {
        self.pending.lock().remove(&self.path);
    }
}

#[cfg(target_os = "macos")]
pub(super) async fn read(folders: &[String], pending: &Pending) -> Vec<CrewDisk> {
    use cm_platform::{MountedVolume, mounted_volumes, volume_name, volume_space};
    use cm_proto::MAX_CREW_DISKS;

    let mut disks: Vec<CrewDisk> = Vec::new();
    let boot = tokio::task::spawn_blocking(|| volume_name(Path::new("/")).ok())
        .await
        .ok()
        .flatten();
    let shown = |volume: &MountedVolume, has_project: bool| {
        let path = volume.mount_point.display().to_string();
        let name = match (&boot, volume.mount_point.file_name()) {
            (Some(boot), _) if is_startup(&path) => boot.clone(),
            (_, Some(name)) => name.to_string_lossy().into_owned(),
            (_, None) => path.clone(),
        };
        let total = Some(volume.total_bytes).filter(|total| *total > 0);
        CrewDisk {
            name: crate::team::stream::clean(&name, 100),
            path: Some(path),
            free_bytes: volume.available_bytes,
            total_bytes: total,
            has_project,
            is_network: !volume.is_local,
            is_low: is_low(volume.available_bytes, total),
        }
    };
    for folder in folders {
        if disks.len() >= MAX_CREW_DISKS {
            break;
        }
        let Some(volume) = pending.read(PathBuf::from(folder), volume_space).await else {
            continue;
        };
        if !has(&disks, &volume.mount_point) {
            disks.push(shown(&volume, true));
        }
    }
    let mounted = tokio::task::spawn_blocking(mounted_volumes)
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    let mut others: Vec<MountedVolume> = mounted
        .into_iter()
        .filter(|volume| is_writable_and_shown(volume) && !has(&disks, &volume.mount_point))
        .collect();
    // The startup disk first: what is built here lands on it too.
    others.sort_by_key(|volume| {
        (
            volume.mount_point != Path::new(STARTUP_DATA),
            volume.mount_point.clone(),
        )
    });
    for volume in others {
        if disks.len() >= MAX_CREW_DISKS {
            break;
        }
        // What the kernel knew of another computer's volume may be old: it is read again.
        let path = volume.mount_point.clone();
        let fresh = pending.read(path, volume_space).await;
        disks.push(shown(fresh.as_ref().unwrap_or(&volume), false));
    }
    disks
}

/// Where only the volumes of the project's folders can be read, and not their size (Windows).
#[cfg(not(target_os = "macos"))]
pub(super) async fn read(folders: &[String], pending: &Pending) -> Vec<CrewDisk> {
    folders_only(folders, pending, cm_platform::volume_info).await
}

#[cfg_attr(target_os = "macos", allow(dead_code))]
pub(super) async fn folders_only(
    folders: &[String],
    pending: &Pending,
    read: fn(&Path) -> io::Result<VolumeInfo>,
) -> Vec<CrewDisk> {
    let mut disks: Vec<CrewDisk> = Vec::new();
    for folder in folders {
        let Some(volume) = pending.read(PathBuf::from(folder), read).await else {
            continue;
        };
        if has(&disks, &volume.mount_point) {
            continue;
        }
        let path = volume.mount_point.display().to_string();
        let name = path.trim_end_matches(['\\', '/']);
        disks.push(CrewDisk {
            name: if name.is_empty() {
                path.clone()
            } else {
                name.to_owned()
            },
            path: Some(path.clone()),
            free_bytes: volume.available_bytes,
            total_bytes: None,
            has_project: true,
            is_network: false,
            is_low: is_low(volume.available_bytes, None),
        });
    }
    disks
}

fn has(disks: &[CrewDisk], mount_point: &Path) -> bool {
    let path = mount_point.display().to_string();
    disks
        .iter()
        .any(|disk| disk.path.as_deref() == Some(path.as_str()))
}

/// The startup disk's data, where this computer's own files are; Finder shows it as the disk
/// mounted at `/`.
const STARTUP_DATA: &str = "/System/Volumes/Data";

/// Whether the volume mounted there is the startup disk.
pub(super) fn is_startup(mount_point: &str) -> bool {
    mount_point == "/" || mount_point == STARTUP_DATA
}

/// The startup disk, external disks and network shares: not a hidden part of the system, not read
/// only (system snapshots, disk images, backups' snapshots), not mounted on demand.
#[cfg(target_os = "macos")]
fn is_writable_and_shown(volume: &cm_platform::MountedVolume) -> bool {
    (volume.is_browsable || volume.mount_point == Path::new(STARTUP_DATA))
        && !volume.is_read_only
        && !volume.is_automounted
        && volume.total_bytes > 0
        && volume.mount_point != Path::new("/")
        && !matches!(volume.file_system.as_str(), "devfs" | "autofs")
}
