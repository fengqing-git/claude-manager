use std::path::Path;

use uuid::Uuid;

use crate::error::{InstanceError, Result};
use crate::store::InstanceRecord;

/// The NIC address already written into a created account's seed. A missing record means
/// Linux has not been created yet; copied accounts can retain a different network identity.
pub fn recorded_network_mac(directory: &Path, account: Uuid) -> Result<Option<String>> {
    if account.is_nil() {
        return Err(InstanceError::Record("invalid account identity".into()));
    }
    let root = match std::fs::symlink_metadata(directory) {
        Ok(root) => root,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => {
            return Err(InstanceError::io("checking the account directory")(error));
        }
    };
    if !root.is_dir() || cm_platform::is_reparse(&root) {
        return Err(InstanceError::Record("invalid account directory".into()));
    }
    let path = directory.join("instance.json");
    let metadata = match std::fs::symlink_metadata(&path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(InstanceError::io("checking the account record")(error)),
    };
    if !metadata.is_file() || cm_platform::is_reparse(&metadata) {
        return Err(InstanceError::Record("invalid account record".into()));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(InstanceError::Record("linked account record".into()));
        }
    }
    let record = InstanceRecord::load(&path)?.ok_or(InstanceError::NotCreated)?;
    Ok(Some(record.network_address(account).to_string()))
}

/// Preserves the NIC identity of an imported private copy without changing its CM identity.
pub fn preserve_copied_network_identity(directory: &Path, source: Uuid) -> Result<()> {
    if source.is_nil() {
        return Err(InstanceError::Record(
            "invalid source network identity".into(),
        ));
    }
    let root = std::fs::symlink_metadata(directory)
        .map_err(InstanceError::io("checking the copied account directory"))?;
    if !root.is_dir() || root.file_type().is_symlink() {
        return Err(InstanceError::Record(
            "invalid copied account directory".into(),
        ));
    }
    let path = directory.join("instance.json");
    let metadata = std::fs::symlink_metadata(&path)
        .map_err(InstanceError::io("checking the copied account record"))?;
    if !metadata.is_file() || metadata.file_type().is_symlink() {
        return Err(InstanceError::Record(
            "invalid copied account record".into(),
        ));
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if metadata.nlink() != 1 {
            return Err(InstanceError::Record("linked copied account record".into()));
        }
    }
    let mut record = InstanceRecord::load(&path)?.ok_or(InstanceError::NotCreated)?;
    if record.network_identity.is_some() {
        return Ok(());
    }
    let temporary = path.with_extension("json.tmp");
    match std::fs::symlink_metadata(&temporary) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(InstanceError::io("checking the copied record temporary")(
                error,
            ));
        }
        Ok(_) => {
            return Err(InstanceError::Record(
                "copied record temporary already exists".into(),
            ));
        }
    }
    record.network_identity = Some(source);
    record.save(&path)?;
    #[cfg(unix)]
    std::fs::File::open(directory)
        .and_then(|file| file.sync_all())
        .map_err(InstanceError::io("syncing the copied account record"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record() -> InstanceRecord {
        let user =
            cm_vm::seed::GuestUser::from_host("copy-user", 501, 20, Path::new("/Users/copy-user"))
                .unwrap();
        InstanceRecord::new(
            "20261001-2618".into(),
            &user,
            "aa:bb:cc:00:00:01".into(),
            "test-laptop".into(),
        )
    }

    #[test]
    fn copy_preserves_network_identity_without_touching_source_or_other_vm_files() {
        let source = tempfile::tempdir().unwrap();
        let copy = tempfile::tempdir().unwrap();
        let original = record();
        original.save(&source.path().join("instance.json")).unwrap();
        let before = std::fs::read(source.path().join("instance.json")).unwrap();
        std::fs::write(copy.path().join("instance.json"), &before).unwrap();
        for name in ["machine-id.bin", "seed.img", "efi-vars.fd"] {
            std::fs::write(copy.path().join(name), name).unwrap();
        }
        let source_id = Uuid::from_u128(41);
        preserve_copied_network_identity(copy.path(), source_id).unwrap();
        let restored = InstanceRecord::load(&copy.path().join("instance.json"))
            .unwrap()
            .unwrap();
        assert_eq!(restored.network_identity, Some(source_id));
        assert_eq!(restored.guest_user, original.guest_user);
        assert_eq!(restored.base_image, original.base_image);
        assert_eq!(
            std::fs::read(source.path().join("instance.json")).unwrap(),
            before
        );
        for name in ["machine-id.bin", "seed.img", "efi-vars.fd"] {
            assert_eq!(
                std::fs::read(copy.path().join(name)).unwrap(),
                name.as_bytes()
            );
        }
        let once = std::fs::read(copy.path().join("instance.json")).unwrap();
        preserve_copied_network_identity(copy.path(), Uuid::from_u128(42)).unwrap();
        assert_eq!(
            std::fs::read(copy.path().join("instance.json")).unwrap(),
            once
        );
    }

    #[test]
    fn recorded_mac_uses_explicit_address_then_the_legacy_copy_identity() {
        let copy = tempfile::tempdir().unwrap();
        let account = Uuid::from_u128(42);
        let source = Uuid::from_u128(41);
        assert_eq!(recorded_network_mac(copy.path(), account).unwrap(), None);
        let mut metadata = record();
        metadata.network_identity = Some(source);
        metadata.save(&copy.path().join("instance.json")).unwrap();
        assert_eq!(
            recorded_network_mac(copy.path(), account).unwrap().unwrap(),
            "aa:bb:cc:00:00:01"
        );

        metadata.network_mac = None;
        metadata.save(&copy.path().join("instance.json")).unwrap();
        assert_eq!(
            recorded_network_mac(copy.path(), account).unwrap().unwrap(),
            cm_model::legacy_mac(&source.to_string())
        );
        metadata.network_identity = None;
        metadata.save(&copy.path().join("instance.json")).unwrap();
        assert_eq!(
            recorded_network_mac(copy.path(), account).unwrap().unwrap(),
            cm_model::legacy_mac(&account.to_string())
        );
    }

    #[test]
    fn old_records_remain_unchanged_until_copy_and_reject_invalid_identity() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("instance.json");
        record().save(&path).unwrap();
        let before = std::fs::read(&path).unwrap();
        assert!(
            !std::str::from_utf8(&before)
                .unwrap()
                .contains("network_identity")
        );
        assert!(preserve_copied_network_identity(dir.path(), Uuid::nil()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), before);
        let mut malformed = serde_json::from_slice::<serde_json::Value>(&before).unwrap();
        malformed["network_identity"] = Uuid::nil().to_string().into();
        std::fs::write(&path, serde_json::to_vec(&malformed).unwrap()).unwrap();
        assert!(InstanceRecord::load(&path).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn copy_rejects_linked_records_and_existing_temporary_paths() {
        use std::os::unix::fs::symlink;
        let source = tempfile::tempdir().unwrap();
        let copy = tempfile::tempdir().unwrap();
        let path = source.path().join("instance.json");
        record().save(&path).unwrap();
        let target = copy.path().join("instance.json");
        symlink(&path, &target).unwrap();
        assert!(preserve_copied_network_identity(copy.path(), Uuid::from_u128(41)).is_err());
        assert!(recorded_network_mac(copy.path(), Uuid::from_u128(41)).is_err());
        std::fs::remove_file(&target).unwrap();
        std::fs::hard_link(&path, &target).unwrap();
        assert!(preserve_copied_network_identity(copy.path(), Uuid::from_u128(41)).is_err());
        assert!(recorded_network_mac(copy.path(), Uuid::from_u128(41)).is_err());
        std::fs::remove_file(&target).unwrap();
        std::fs::copy(&path, &target).unwrap();
        symlink(&path, target.with_extension("json.tmp")).unwrap();
        assert!(preserve_copied_network_identity(copy.path(), Uuid::from_u128(41)).is_err());
        assert_eq!(
            InstanceRecord::load(&path)
                .unwrap()
                .unwrap()
                .network_identity,
            None
        );
    }
}
