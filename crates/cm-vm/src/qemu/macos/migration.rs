//! Moves an account from Virtualization.framework to QEMU the first time it starts.
//!
//! The disk stays as it is. Linux only needs the bridge, which arrives on a replaced seed, so
//! the backups cover the one change plus whatever that first boot writes. They are clones, so
//! they cost almost nothing, and are removed once the account has booted.

use std::path::{Path, PathBuf};

use uuid::Uuid;

use crate::error::VmError;
use crate::seed::{GuestBridge, mac_seed};
use crate::spec::VmSpec;
use crate::{disk, sys};

const BACKUP_SUFFIX: &str = "pre-qemu";

pub(super) fn prepare(spec: &VmSpec, bridge: &GuestBridge) -> Result<(), VmError> {
    let instance = Uuid::parse_str(&spec.id)
        .map_err(|_| VmError::InvalidSpec("the instance id is not a UUID".into()))?;
    if !mac_seed::has_bridge(&spec.seed_disk)? {
        // In this order: if the backup fails nothing has changed, and a backup left by an
        // interrupted attempt is the older state, so it is kept.
        backup(&spec.root_disk)?;
        backup(&spec.seed_disk)?;
        tracing::info!(instance = %spec.id, "moving this account to QEMU");
    }
    mac_seed::migrate(&spec.seed_disk, instance, spec.guest_owner, bridge)?;
    Ok(())
}

pub(super) fn finish(spec: &VmSpec) -> Result<(), VmError> {
    for file in [&spec.root_disk, &spec.seed_disk] {
        match std::fs::remove_file(backup_path(file)) {
            Ok(()) => {
                tracing::info!(instance = %spec.id, "removed a pre-migration backup");
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(VmError::io("removing a pre-migration backup")(error)),
        }
    }
    Ok(())
}

fn backup(file: &Path) -> Result<(), VmError> {
    let target = backup_path(file);
    if target.exists() {
        return Ok(());
    }
    let mut partial = target.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let _ = std::fs::remove_file(&partial);
    let cloned = match sys::clone_file(file, &partial) {
        Ok(()) => Ok(()),
        Err(error) if disk::is_clone_unsupported(&error) => disk::sparse_copy(file, &partial),
        Err(error) => Err(error),
    };
    let result = cloned.and_then(|()| std::fs::rename(&partial, &target));
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result.map_err(VmError::io("backing up an account before moving it"))
}

fn backup_path(file: &Path) -> PathBuf {
    let mut path = file.as_os_str().to_owned();
    path.push(".");
    path.push(BACKUP_SUFFIX);
    PathBuf::from(path)
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::seed::tests::{sample_bridge_for_arm, sample_config};
    use crate::spec::{GuestOwner, MacAddress, NicSpec, ShareSet};

    fn fixture(directory: &Path, seed_bridge: Option<&GuestBridge>) -> VmSpec {
        let config = sample_config();
        let seed = directory.join("seed.img");
        crate::seed::write_seed_with_bridge(&config, &seed, seed_bridge).unwrap();
        let disk = directory.join("disk.img");
        std::fs::write(&disk, b"linux").unwrap();
        VmSpec {
            id: config.instance_id.to_string(),
            cpus: 2,
            memory_mib: 2048,
            root_disk: disk,
            seed_disk: seed,
            nics: vec![NicSpec {
                mac: MacAddress::for_instance("x"),
                mtu: NicSpec::DEFAULT_MTU,
            }],
            shares: ShareSet::default(),
            state_dir: directory.to_owned(),
            guest_owner: GuestOwner { uid: 501, gid: 20 },
            hardware: None,
            hidden: Vec::new(),
            seed_identity: None,
        }
    }

    #[test]
    fn an_old_account_is_backed_up_once_and_keeps_its_disk() {
        let directory = tempfile::tempdir().unwrap();
        let spec = fixture(directory.path(), None);
        let bridge = sample_bridge_for_arm();
        let original_seed = std::fs::read(&spec.seed_disk).unwrap();

        prepare(&spec, &bridge).unwrap();

        assert_eq!(std::fs::read(&spec.root_disk).unwrap(), b"linux");
        let root_backup = backup_path(&spec.root_disk);
        let seed_backup = backup_path(&spec.seed_disk);
        assert_eq!(std::fs::read(&root_backup).unwrap(), b"linux");
        assert_eq!(std::fs::read(&seed_backup).unwrap(), original_seed);
        assert!(mac_seed::has_bridge(&spec.seed_disk).unwrap());

        // A second start before the first boot finished keeps the same backups.
        std::fs::write(&spec.root_disk, b"changed by boot").unwrap();
        prepare(&spec, &bridge).unwrap();
        assert_eq!(std::fs::read(&root_backup).unwrap(), b"linux");

        finish(&spec).unwrap();
        assert!(!root_backup.exists());
        assert!(!seed_backup.exists());
        assert_eq!(std::fs::read(&spec.root_disk).unwrap(), b"changed by boot");
    }

    #[test]
    fn a_new_account_makes_no_backup() {
        let directory = tempfile::tempdir().unwrap();
        let bridge = sample_bridge_for_arm();
        let spec = fixture(directory.path(), Some(&bridge));
        prepare(&spec, &bridge).unwrap();
        assert!(!backup_path(&spec.root_disk).exists());
        assert!(!backup_path(&spec.seed_disk).exists());
        finish(&spec).unwrap();
    }
}
