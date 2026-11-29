use sha2::{Digest, Sha256};
use uuid::Uuid;

pub(super) fn volume_id(instance: Uuid) -> u32 {
    let mut hash = Sha256::new();
    hash.update(b"cm-seed-volume-v1\0");
    hash.update(instance.as_bytes());
    let digest = hash.finalize();
    let value = u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]);
    match value {
        0 | 0x1234_5678 => value + 1,
        _ => value,
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;
    use crate::seed::{tests::sample_config, write_seed};

    fn read_id(path: &Path) -> u32 {
        let image = std::fs::File::open(path).unwrap();
        fatfs::FileSystem::new(image, fatfs::FsOptions::new())
            .unwrap()
            .volume_id()
    }

    #[test]
    fn seed_filesystems_differ_between_accounts_and_stay_stable_when_rebuilt() {
        let directory = tempfile::tempdir().unwrap();
        let first = directory.path().join("first.img");
        let second = directory.path().join("second.img");
        let mut config = sample_config();
        write_seed(&config, &first).unwrap();
        let before = read_id(&first);
        assert_ne!(before, 0);
        assert_ne!(before, 0x1234_5678);

        config.instance_id = Uuid::from_u128(42);
        write_seed(&config, &second).unwrap();
        assert_ne!(before, read_id(&second));

        write_seed(&sample_config(), &first).unwrap();
        assert_eq!(before, read_id(&first));
    }

    #[cfg(not(windows))]
    #[test]
    fn legacy_seed_volume_id_survives_bridge_upgrade_and_account_copy() {
        use std::io::{Seek, SeekFrom, Write};

        use crate::seed::{mac_seed, tests::sample_bridge_for_arm};

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("legacy.img");
        let config = sample_config();
        write_seed(&config, &path).unwrap();
        let mut image = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
        image.seek(SeekFrom::Start(39)).unwrap();
        image.write_all(&0x1234_5678u32.to_le_bytes()).unwrap();
        image.sync_all().unwrap();
        drop(image);
        assert_eq!(read_id(&path), 0x1234_5678);

        let owner = crate::GuestOwner { uid: 501, gid: 20 };
        mac_seed::migrate(&path, config.instance_id, owner, &sample_bridge_for_arm()).unwrap();
        assert_eq!(read_id(&path), 0x1234_5678);
        mac_seed::rebind_copy(&path, config.instance_id, Uuid::from_u128(42)).unwrap();
        assert_eq!(read_id(&path), 0x1234_5678);
    }
}
