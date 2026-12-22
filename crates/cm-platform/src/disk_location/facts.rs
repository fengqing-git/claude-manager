//! What is known of the disk a location is on, for whoever reports it and decides nothing.

use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use super::{system, within};

/// Every question behind the facts gives up sooner than this, but a disk itself may hang.
const TIMEOUT: Duration = Duration::from_secs(20);

/// The disk a folder is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskFacts {
    /// Its volume, such as `/Volumes/T7` or `D:\`.
    pub mount_point: PathBuf,
    /// Spelled for people, such as `APFS`.
    pub file_system: String,
    pub available_bytes: u64,
    /// It can be unplugged. The one this computer started from does not count.
    pub is_external: bool,
    /// `None` when the system does not say.
    pub is_encrypted: Option<bool>,
}

/// The facts of the disk that `folder` is on, such as a location, which it does not open. Whether
/// accounts' disks can live there is for `check_disk_folder` to say. Blocks for 20 seconds at most.
///
/// `NotFound`: there is no such folder, as when its disk is not connected. `TimedOut`: the disk
/// does not answer. `Unsupported`: on Windows, the drive letter stands for something other than a
/// disk of this computer. `InvalidInput`: `folder` is no full path.
pub fn disk_facts(folder: &Path) -> io::Result<DiskFacts> {
    let folder = folder.to_owned();
    within(TIMEOUT, move || {
        let disk = system::disk(&folder)?;
        let (is_external, is_encrypted) = system::notices(&disk);
        Ok(DiskFacts {
            mount_point: disk.mount_point,
            file_system: disk.file_system,
            available_bytes: disk.available_bytes,
            is_external,
            is_encrypted,
        })
    })
    .unwrap_or_else(|| Err(io::ErrorKind::TimedOut.into()))
}

#[cfg(test)]
mod tests {
    use super::super::tests::{chosen, rules};
    use super::super::{check_disk_folder, prepare_disk_location};
    use super::*;

    #[test]
    fn the_facts_of_a_locations_disk_are_those_it_was_chosen_with() {
        let (_dir, folder) = chosen();
        let checked = check_disk_folder(&folder, &rules()).unwrap();
        let made = prepare_disk_location(&folder, &rules()).unwrap();
        let facts = disk_facts(&made.root).unwrap();
        assert!(facts.available_bytes > 0, "{facts:?}");
        assert_eq!(
            facts,
            DiskFacts {
                mount_point: checked.mount_point,
                file_system: checked.file_system,
                available_bytes: facts.available_bytes,
                is_external: checked.is_external,
                is_encrypted: checked.is_encrypted,
            }
        );
        let kind = |path: &Path| disk_facts(path).unwrap_err().kind();
        assert_eq!(kind(&folder.join("gone")), io::ErrorKind::NotFound);
        assert_eq!(kind(Path::new("disk")), io::ErrorKind::InvalidInput);
    }
}
