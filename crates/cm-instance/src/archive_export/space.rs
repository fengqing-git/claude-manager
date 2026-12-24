//! Room on the computer's disks for an export. Where they cannot be cloned, the Linux disk and
//! the base image are copied, taking what they take on their own disks; the worker then writes a
//! new Linux disk, which takes no more than the original does. Checked before anything is
//! copied, and asked again when the worker fails, before anything is cleaned up.

use std::fs::File;
use std::path::{Path, PathBuf};

use crate::error::{InstanceError, Result};

/// Left free on each disk the export writes to, for the rest of the computer and for what the
/// estimate misses; a failed export that left less ran out of room.
const RESERVE: u64 = 1 << 30;
/// What the worker writes to its own disk: its logs, and the changes of a journal replay.
const WORKER_WRITES: u64 = 256 << 20;

/// Bytes an export puts in the workspace and on the worker's disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Costs {
    workspace: u64,
    worker: u64,
}

fn costs(source: u64, source_clones: bool, base: u64, base_clones: bool) -> Costs {
    let copy = if source_clones { 0 } else { source };
    let worker = if base_clones { 0 } else { base };
    Costs {
        workspace: copy + source,
        worker: worker + WORKER_WRITES,
    }
}

/// Blocks. Bytes that have to be free on the disk of `folder` for an export of the Linux disk at
/// `source` to work in it, besides what its worker takes on the accounts' disk.
pub fn export_space_needed(source: &Path, folder: &Path) -> Result<u64> {
    let bytes = cm_vm::disk::allocated_bytes(&super::files::open(source)?)
        .map_err(InstanceError::io("measuring the Linux disk"))?;
    let clones = cm_vm::disk::clones_for_free(source, folder);
    Ok(costs(bytes, clones, 0, true)
        .workspace
        .saturating_add(RESERVE))
}

/// A disk the export writes to: a folder on it, where it is mounted, and the bytes free there
/// before the export and those the export puts there.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Volume {
    folder: PathBuf,
    mount_point: PathBuf,
    available: u64,
    needed: u64,
}

/// The disks an export writes to: the workspace's, and the accounts' when it is another one.
#[derive(Debug)]
pub(super) struct Room {
    volumes: Vec<Volume>,
}

impl Room {
    /// What the export of `source` will put in `workspace` and, for its worker cloned from
    /// `base`, in `instances`, and what those disks have free. Disks that cannot be measured
    /// are not checked: the export itself still finds out.
    pub(super) fn measure(
        workspace: &Path,
        instances: &Path,
        source: (&File, &Path),
        base: &Path,
    ) -> Self {
        Self::try_measure(workspace, instances, source, base).unwrap_or_else(|error| {
            let (context, os_error) = match &error {
                InstanceError::Io { context, source } => (Some(*context), source.raw_os_error()),
                _ => (None, None),
            };
            tracing::warn!(
                context,
                os_error,
                "the free disk space for the export could not be measured"
            );
            Self {
                volumes: Vec::new(),
            }
        })
    }

    fn try_measure(
        workspace: &Path,
        instances: &Path,
        source: (&File, &Path),
        base: &Path,
    ) -> Result<Self> {
        let (source_file, source_path) = source;
        let source_bytes = cm_vm::disk::allocated_bytes(source_file)
            .map_err(InstanceError::io("measuring the Linux disk"))?;
        let base_bytes = File::open(base)
            .and_then(|file| cm_vm::disk::allocated_bytes(&file))
            .map_err(InstanceError::io("measuring the base image"))?;
        let costs = costs(
            source_bytes,
            cm_vm::disk::clones_for_free(source_path, workspace),
            base_bytes,
            cm_vm::disk::clones_for_free(base, instances),
        );
        Ok(Self {
            volumes: arrange(volume(workspace)?, volume(instances)?, costs),
        })
    }

    /// Fails with the bytes needed and free on the first disk without room for the export.
    pub(super) fn check(&self) -> Result<()> {
        match shortfall(&self.volumes) {
            Some(volume) => {
                let needed = volume.needed.saturating_add(RESERVE);
                tracing::warn!(
                    needed,
                    available = volume.available,
                    "the computer's disk has too little free space for the export"
                );
                Err(InstanceError::NotEnoughHostDisk {
                    drive: drive(&volume.mount_point),
                    needed: Some(needed),
                    available: Some(volume.available),
                })
            }
            None => Ok(()),
        }
    }

    /// `error`, or that the export ran out of room: the copier said a tool found none, or a
    /// disk the export writes to is nearly full now, before anything is cleaned up.
    pub(super) fn after_failure(&self, error: InstanceError) -> InstanceError {
        let left: Vec<_> = self
            .volumes
            .iter()
            .map(|volume| {
                cm_platform::volume_info(&volume.folder)
                    .ok()
                    .map(|info| info.available_bytes)
            })
            .collect();
        match ran_out(&left, super::refusal::ran_out_of_room(&error)) {
            Some(index) => {
                tracing::warn!(
                    available = left.get(index).copied().flatten(),
                    "the export ran out of room on the computer's disk"
                );
                InstanceError::NotEnoughHostDisk {
                    drive: self
                        .volumes
                        .get(index)
                        .and_then(|volume| drive(&volume.mount_point)),
                    needed: None,
                    available: None,
                }
            }
            None => error,
        }
    }
}

fn volume(folder: &Path) -> Result<(PathBuf, cm_platform::VolumeInfo)> {
    let info = cm_platform::volume_info(folder)
        .map_err(InstanceError::io("measuring the free disk space"))?;
    Ok((folder.to_owned(), info))
}

/// One volume when the workspace and the accounts share a disk, else one for each.
fn arrange(
    workspace: (PathBuf, cm_platform::VolumeInfo),
    instances: (PathBuf, cm_platform::VolumeInfo),
    costs: Costs,
) -> Vec<Volume> {
    let volume = |(folder, info): (PathBuf, cm_platform::VolumeInfo), needed| Volume {
        folder,
        mount_point: info.mount_point,
        available: info.available_bytes,
        needed,
    };
    if workspace.1.mount_point == instances.1.mount_point {
        vec![volume(workspace, costs.workspace + costs.worker)]
    } else {
        vec![
            volume(workspace, costs.workspace),
            volume(instances, costs.worker),
        ]
    }
}

fn shortfall(volumes: &[Volume]) -> Option<&Volume> {
    volumes
        .iter()
        .find(|volume| volume.available < volume.needed.saturating_add(RESERVE))
}

/// Which disk a failed export ran out of room on: the first one nearly full, else the
/// workspace's when a tool said so, as that is where the new disk is written.
fn ran_out(left: &[Option<u64>], tool_said_so: bool) -> Option<usize> {
    left.iter()
        .position(|left| left.is_some_and(|left| left < RESERVE))
        .or(tool_said_so.then_some(0))
}

/// The drive letter of a Windows volume mounted at its drive's root.
fn drive(mount_point: &Path) -> Option<char> {
    if cfg!(windows) {
        mount_point.to_str().and_then(drive_letter)
    } else {
        None
    }
}

fn drive_letter(mount_point: &str) -> Option<char> {
    let root = mount_point.strip_prefix(r"\\?\").unwrap_or(mount_point);
    match root.as_bytes() {
        [letter, b':', b'\\'] if letter.is_ascii_alphabetic() => {
            Some(char::from(letter.to_ascii_uppercase()))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1 << 30;

    fn info(mount_point: &str, available: u64) -> cm_platform::VolumeInfo {
        cm_platform::VolumeInfo {
            mount_point: PathBuf::from(mount_point),
            available_bytes: available,
        }
    }

    fn room(workspace: u64, instances: u64, shared: bool, costs: Costs) -> Room {
        let other = if shared { "C:\\" } else { "D:\\" };
        Room {
            volumes: arrange(
                (PathBuf::from("workspace"), info("C:\\", workspace)),
                (PathBuf::from("instances"), info(other, instances)),
                costs,
            ),
        }
    }

    fn needed_and_available(error: InstanceError) -> (Option<u64>, Option<u64>) {
        match error {
            InstanceError::NotEnoughHostDisk {
                needed, available, ..
            } => (needed, available),
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn without_clones_the_disk_and_base_image_are_copied_as_they_take_on_disk() {
        let costs = costs(12 * GIB, false, GIB, false);
        assert_eq!(costs.workspace, 24 * GIB, "the copy and the new disk");
        assert_eq!(costs.worker, GIB + WORKER_WRITES);
    }

    #[test]
    fn clones_cost_only_the_new_disk_and_the_workers_own_writes() {
        let costs = costs(12 * GIB, true, GIB, true);
        assert_eq!(costs.workspace, 12 * GIB);
        assert_eq!(costs.worker, WORKER_WRITES);
    }

    #[test]
    fn refuses_before_copying_and_says_how_much_the_export_needs() {
        let costs = costs(12 * GIB, false, GIB, false);
        let needed = 25 * GIB + WORKER_WRITES + RESERVE;
        let error = room(14 * GIB, 14 * GIB, true, costs).check().unwrap_err();
        assert_eq!(needed_and_available(error), (Some(needed), Some(14 * GIB)));
        assert!(room(needed, needed, true, costs).check().is_ok());
        assert!(room(needed - 1, needed - 1, true, costs).check().is_err());
    }

    #[test]
    fn a_mac_export_that_clones_is_not_held_to_the_copies() {
        let costs = costs(12 * GIB, true, GIB, true);
        assert!(room(14 * GIB, 14 * GIB, true, costs).check().is_ok());
        assert!(room(12 * GIB, 12 * GIB, true, costs).check().is_err());
    }

    #[test]
    fn separate_disks_are_each_held_to_what_goes_on_them() {
        let costs = costs(4 * GIB, false, GIB, false);
        let workspace = 8 * GIB + RESERVE;
        let worker = GIB + WORKER_WRITES + RESERVE;
        assert!(room(workspace, worker, false, costs).check().is_ok());
        let error = room(workspace, worker - 1, false, costs)
            .check()
            .unwrap_err();
        assert_eq!(
            needed_and_available(error),
            (Some(worker), Some(worker - 1))
        );
        assert!(room(workspace - 1, worker, false, costs).check().is_err());
    }

    #[test]
    fn a_folder_needs_what_the_export_in_it_is_held_to() {
        let directory = tempfile::tempdir().unwrap();
        cm_platform::create_private_dir(directory.path()).unwrap();
        let source = directory.path().join("disk.img");
        std::fs::write(&source, vec![1u8; 4 << 20]).unwrap();
        let bytes = cm_vm::disk::allocated_bytes(&File::open(&source).unwrap()).unwrap();
        let clones = cm_vm::disk::clones_for_free(&source, directory.path());
        let costs = costs(bytes, clones, GIB, false);

        let needed = export_space_needed(&source, directory.path()).unwrap();

        assert!(needed >= bytes + RESERVE);
        assert!(room(needed, 9 * GIB, false, costs).check().is_ok());
        assert!(room(needed - 1, 9 * GIB, false, costs).check().is_err());
        assert!(export_space_needed(&directory.path().join("missing"), directory.path()).is_err());
    }

    #[test]
    fn a_failure_with_a_nearly_full_disk_or_a_tool_that_found_no_room_ran_out_of_room() {
        assert_eq!(ran_out(&[Some(RESERVE - 1)], false), Some(0));
        assert_eq!(ran_out(&[Some(10 * GIB), Some(0)], false), Some(1));
        assert_eq!(ran_out(&[Some(10 * GIB)], true), Some(0));
        assert_eq!(ran_out(&[Some(10 * GIB), Some(RESERVE)], false), None);
        assert_eq!(
            ran_out(&[None], false),
            None,
            "an unreadable disk proves nothing"
        );
    }

    #[test]
    fn a_failure_with_room_left_keeps_its_own_error() {
        let directory = tempfile::tempdir().unwrap();
        let room = Room {
            volumes: arrange(
                volume(directory.path()).unwrap(),
                volume(directory.path()).unwrap(),
                costs(GIB, false, GIB, false),
            ),
        };
        let failed = InstanceError::GuestCommand {
            action: "excluding conversations from the exported disk",
            detail: "filesystem_tool_failed".into(),
        };
        let free = cm_platform::volume_info(directory.path())
            .unwrap()
            .available_bytes;
        let error = room.after_failure(failed);
        if free >= RESERVE {
            assert!(
                matches!(error, InstanceError::GuestCommand { .. }),
                "{error:?}"
            );
        } else {
            assert!(matches!(error, InstanceError::NotEnoughHostDisk { .. }));
        }
    }

    #[test]
    fn a_disk_that_cannot_be_measured_is_not_checked_but_a_tool_can_still_say_it_is_full() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("disk.img");
        let source = cm_vm::disk::create_sparse_disk(&source_path, 64 << 20).unwrap();
        let missing = directory.path().join("missing-base.raw");
        let room = Room::measure(
            directory.path(),
            directory.path(),
            (&source, &source_path),
            &missing,
        );
        assert!(room.volumes.is_empty());
        assert!(room.check().is_ok());
        let full = InstanceError::GuestCommand {
            action: "writing the exported disk",
            detail: "filesystem_tool_failed".into(),
        };
        assert!(super::super::refusal::ran_out_of_room(&full));
        assert!(matches!(
            room.after_failure(full),
            InstanceError::NotEnoughHostDisk {
                drive: None,
                needed: None,
                available: None
            }
        ));
    }

    #[test]
    fn names_the_drive_only_at_a_drive_root() {
        assert_eq!(drive_letter("C:\\"), Some('C'));
        assert_eq!(drive_letter("d:\\"), Some('D'));
        assert_eq!(drive_letter(r"\\?\E:\"), Some('E'));
        assert_eq!(drive_letter(r"C:\Mounts\Data\"), None);
        assert_eq!(drive_letter("/System/Volumes/Data"), None);
        assert_eq!(drive_letter("1:\\"), None);
    }

    #[test]
    fn measures_the_disks_a_real_export_writes_to() {
        let directory = tempfile::tempdir().unwrap();
        let source_path = directory.path().join("disk.img");
        let source = cm_vm::disk::create_sparse_disk(&source_path, 64 << 20).unwrap();
        let base = directory.path().join("base.raw");
        std::fs::write(&base, vec![1u8; 1 << 20]).unwrap();
        let room = Room::measure(
            directory.path(),
            directory.path(),
            (&source, &source_path),
            &base,
        );
        assert_eq!(room.volumes.len(), 1);
        let volume = &room.volumes[0];
        assert!(volume.needed >= WORKER_WRITES);
        assert!(
            volume.needed < WORKER_WRITES + (8 << 20),
            "{}",
            volume.needed
        );
    }
}
