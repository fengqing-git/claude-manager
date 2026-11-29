//! Keeps a macOS seed carrying the current bridge. Identity, keys and network settings stay
//! exactly as they were, so cloud-init sees the same instance and redoes nothing but `bootcmd`.

use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use fatfs::{FileSystem, FsOptions};
use serde_json::Value;
use uuid::Uuid;
use zeroize::Zeroizing;

use super::{BRIDGE_ONLY_SEED_SIZE, GuestBridge, VOLUME_LABEL, fat, mac_bootstrap};
use crate::error::VmError;
use crate::spec::GuestOwner;

const HEADER: &[u8] = b"#cloud-config\n";
const CONFIG_LIMIT: u64 = 256 * 1024;
const BRIDGE_FILE: &str = "cm-bridge";
const CHECKSUMS_FILE: &str = "cm-checksums";
const IDENTITY_FILE: &str = "/etc/cm/seed.json";

/// Whether the seed already carries a bridge program, of whatever version.
pub(crate) fn has_bridge(path: &Path) -> Result<bool, VmError> {
    let mut seed = open(path)?;
    let volume = FileSystem::new(&mut seed, FsOptions::new()).map_err(invalid)?;
    let found = volume
        .root_dir()
        .iter()
        .filter_map(Result::ok)
        .any(|entry| entry.file_name() == BRIDGE_FILE);
    Ok(found)
}

/// Rewrites the seed when it lacks this bridge. Returns whether it changed. Blocking.
pub(crate) fn migrate(
    path: &Path,
    instance: Uuid,
    owner: GuestOwner,
    bridge: &GuestBridge,
) -> Result<bool, VmError> {
    bridge
        .validate()
        .map_err(|error| VmError::InvalidSpec(error.to_string()))?;
    let found = read_seed(path)?;
    let user_data = updated_user_data(&found.user_data, instance, owner)?;
    let checksums = bridge.checksum_file();
    let is_current = found.user_data.as_slice() == user_data.as_slice()
        && found.bridge.as_deref() == Some(bridge.helper.as_slice())
        && found.checksums.as_deref() == Some(checksums.as_bytes());
    if is_current {
        return Ok(false);
    }
    let files: [(&str, &[u8]); 5] = [
        ("meta-data", &found.meta_data),
        ("user-data", &user_data),
        ("network-config", &found.network_config),
        (BRIDGE_FILE, &bridge.helper),
        (CHECKSUMS_FILE, checksums.as_bytes()),
    ];
    replace_volume(path, BRIDGE_ONLY_SEED_SIZE, found.volume_id, &files)?;
    Ok(true)
}

/// Hands a copied seed to the copy's new account id. `meta-data` keeps its id, so cloud-init does
/// not provision the copied Linux again. Copies made by older apps still name the account they
/// came from, so the id to replace is read from the seed instead of assumed to be `source`.
/// Blocking.
pub fn rebind_copy(path: &Path, source: Uuid, target: Uuid) -> Result<(), VmError> {
    let found = read_seed(path)?;
    let current = seed_identity(&found.user_data)?;
    let size = std::fs::symlink_metadata(path)
        .map_err(VmError::io("reading the seed's size"))?
        .len();
    // Anything larger is not a seed made for a Mac, and rewriting it would lose its other files.
    if target.is_nil() || target == source || target == current || size > BRIDGE_ONLY_SEED_SIZE {
        return Err(unknown());
    }
    let (from, to) = (current.to_string(), target.to_string());
    let mut user_data = found.user_data;
    let mut offset = 0;
    while let Some(position) = user_data[offset..]
        .windows(from.len())
        .position(|part| part == from.as_bytes())
    {
        let start = offset + position;
        offset = start + from.len();
        user_data[start..offset].copy_from_slice(to.as_bytes());
    }
    let mut files: Vec<(&str, &[u8])> = vec![
        ("meta-data", &found.meta_data),
        ("user-data", &user_data),
        ("network-config", &found.network_config),
    ];
    if let Some(bridge) = &found.bridge {
        files.push((BRIDGE_FILE, bridge));
    }
    if let Some(checksums) = &found.checksums {
        files.push((CHECKSUMS_FILE, checksums));
    }
    replace_volume(path, size, found.volume_id, &files)
}

fn seed_identity(raw: &[u8]) -> Result<Uuid, VmError> {
    let body = raw.strip_prefix(HEADER).ok_or_else(unknown)?;
    let document: Value = serde_json::from_slice(body).map_err(|_| unknown())?;
    let files = document
        .get("write_files")
        .and_then(Value::as_array)
        .ok_or_else(unknown)?;
    let mut identities = files
        .iter()
        .filter(|file| file.get("path").and_then(Value::as_str) == Some(IDENTITY_FILE));
    let identity = identities.next().ok_or_else(unknown)?;
    if identities.next().is_some() {
        return Err(unknown());
    }
    let content = identity
        .get("content")
        .and_then(Value::as_str)
        .ok_or_else(unknown)?;
    let info: Value = serde_json::from_str(content).map_err(|_| unknown())?;
    info.get("instance_id")
        .and_then(Value::as_str)
        .and_then(|name| name.strip_prefix("cm-"))
        .and_then(|id| Uuid::parse_str(id).ok())
        .ok_or_else(unknown)
}

fn replace_volume(
    path: &Path,
    size: u64,
    volume_id: u32,
    files: &[(&str, &[u8])],
) -> Result<(), VmError> {
    let mut partial = path.as_os_str().to_owned();
    partial.push(".partial");
    let partial = PathBuf::from(partial);
    let _ = std::fs::remove_file(&partial);
    let result = fat::write_volume(&partial, size, VOLUME_LABEL, volume_id, files)
        .and_then(|()| std::fs::rename(&partial, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&partial);
    }
    result.map_err(VmError::io("replacing the seed"))
}

struct FoundSeed {
    volume_id: u32,
    meta_data: Vec<u8>,
    network_config: Vec<u8>,
    user_data: Zeroizing<Vec<u8>>,
    bridge: Option<Vec<u8>>,
    checksums: Option<Vec<u8>>,
}

fn read_seed(path: &Path) -> Result<FoundSeed, VmError> {
    let mut seed = open(path)?;
    let volume = FileSystem::new(&mut seed, FsOptions::new()).map_err(invalid)?;
    let root = volume.root_dir();
    let read_required = |name: &str, limit: u64| -> Result<Vec<u8>, VmError> {
        read_limited(root.open_file(name).map_err(invalid)?, limit).map_err(invalid)
    };
    let read_optional = |name: &str, limit: u64| -> Result<Option<Vec<u8>>, VmError> {
        match root.open_file(name) {
            Ok(file) => read_limited(file, limit).map(Some).map_err(invalid),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(invalid(error)),
        }
    };
    Ok(FoundSeed {
        volume_id: volume.volume_id(),
        meta_data: read_required("meta-data", CONFIG_LIMIT)?,
        network_config: read_required("network-config", CONFIG_LIMIT)?,
        user_data: Zeroizing::new(read_required("user-data", CONFIG_LIMIT)?),
        bridge: read_optional(BRIDGE_FILE, 16 << 20)?,
        checksums: read_optional(CHECKSUMS_FILE, CONFIG_LIMIT)?,
    })
}

fn read_limited(file: impl Read, limit: u64) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    file.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "a seed file is too large",
        ));
    }
    Ok(bytes)
}

/// The one change: the current bootstrap as the last `bootcmd` entry.
fn updated_user_data(
    raw: &[u8],
    instance: Uuid,
    owner: GuestOwner,
) -> Result<Zeroizing<Vec<u8>>, VmError> {
    let body = raw.strip_prefix(HEADER).ok_or_else(unknown)?;
    let mut document: Value = serde_json::from_slice(body).map_err(|_| unknown())?;
    let commands = document
        .get_mut("bootcmd")
        .and_then(Value::as_array_mut)
        .ok_or_else(unknown)?;
    let script = mac_bootstrap::script(instance, owner.uid, owner.gid);
    let entry = serde_json::json!(["sh", "-c", script]);
    commands.retain(|command| {
        !command
            .as_array()
            .and_then(|parts| parts.last())
            .and_then(Value::as_str)
            .is_some_and(|text| text.starts_with(mac_bootstrap::MARKER))
    });
    commands.push(entry);
    let mut output = Zeroizing::new(Vec::with_capacity(raw.len() + 4096));
    output.extend_from_slice(HEADER);
    serde_json::to_writer_pretty(&mut *output, &document)
        .map_err(|error| VmError::Protocol(error.to_string()))?;
    output.push(b'\n');
    // Formatting differences must not count as a change.
    let is_same = serde_json::from_slice::<Value>(body).is_ok_and(|old| old == document);
    if is_same {
        return Ok(Zeroizing::new(raw.to_vec()));
    }
    Ok(output)
}

fn open(path: &Path) -> Result<File, VmError> {
    OpenOptions::new()
        .read(true)
        .write(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(VmError::io("opening the seed"))
}

fn invalid(error: impl std::error::Error + Send + Sync + 'static) -> VmError {
    VmError::Io {
        context: "reading the seed",
        source: io::Error::other(error),
    }
}

fn unknown() -> VmError {
    VmError::InvalidSpec("the seed's user-data has an unknown form; left untouched".into())
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::super::tests::{sample_bridge_for_arm, sample_config};
    use super::super::{write_seed, write_seed_with_bridge};
    use super::*;

    const OWNER: GuestOwner = GuestOwner { uid: 501, gid: 20 };

    fn contents(path: &Path) -> FoundSeed {
        read_seed(path).unwrap()
    }

    #[test]
    fn an_old_seed_gets_the_bridge_and_keeps_everything_else() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        write_seed(&config, &path).unwrap();
        assert!(!has_bridge(&path).unwrap());
        let before = contents(&path);

        let bridge = sample_bridge_for_arm();
        assert!(migrate(&path, config.instance_id, OWNER, &bridge).unwrap());

        assert!(has_bridge(&path).unwrap());
        let after = contents(&path);
        assert_eq!(after.volume_id, before.volume_id);
        assert_eq!(after.meta_data, before.meta_data);
        assert_eq!(after.network_config, before.network_config);
        assert_eq!(after.bridge.as_deref(), Some(bridge.helper.as_slice()));

        let old: Value = serde_json::from_slice(&before.user_data[HEADER.len()..]).unwrap();
        let mut new: Value = serde_json::from_slice(&after.user_data[HEADER.len()..]).unwrap();
        let commands = new["bootcmd"].as_array_mut().unwrap();
        let added = commands.pop().unwrap();
        assert!(added[2].as_str().unwrap().contains(mac_bootstrap::MARKER));
        assert_eq!(new, old, "only bootcmd may change");
    }

    #[test]
    fn a_current_seed_is_left_alone() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        let bridge = sample_bridge_for_arm();
        write_seed(&config, &path).unwrap();
        assert!(migrate(&path, config.instance_id, OWNER, &bridge).unwrap());
        let bytes = std::fs::read(&path).unwrap();
        assert!(!migrate(&path, config.instance_id, OWNER, &bridge).unwrap());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    #[test]
    fn a_new_seed_needs_no_change() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        let bridge = sample_bridge_for_arm();
        write_seed_with_bridge(&config, &path, Some(&bridge)).unwrap();
        assert!(!migrate(&path, config.instance_id, OWNER, &bridge).unwrap());
    }

    #[test]
    fn a_new_bridge_replaces_the_old_one() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        let bridge = sample_bridge_for_arm();
        write_seed_with_bridge(&config, &path, Some(&bridge)).unwrap();
        let mut newer = bridge.clone();
        newer.helper[200] = 7;
        newer.helper_sha256 = sha2::Sha256::digest(&newer.helper).into();
        assert!(migrate(&path, config.instance_id, OWNER, &newer).unwrap());
        assert_eq!(
            contents(&path).bridge.as_deref(),
            Some(newer.helper.as_slice())
        );
    }

    #[test]
    fn an_unknown_seed_is_left_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        fat::write_volume(
            &path,
            super::super::SEED_SIZE,
            VOLUME_LABEL,
            0x1234_5678,
            &[
                ("meta-data", b"a"),
                ("network-config", b"b"),
                ("user-data", b"not cloud-config"),
            ],
        )
        .unwrap();
        let bytes = std::fs::read(&path).unwrap();
        let config = sample_config();
        assert!(migrate(&path, config.instance_id, OWNER, &sample_bridge_for_arm()).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bytes);
    }

    fn user_data_text(path: &Path) -> String {
        String::from_utf8(contents(path).user_data.to_vec()).unwrap()
    }

    #[test]
    fn a_copy_takes_the_new_id_and_keeps_everything_else() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        let bridge = sample_bridge_for_arm();
        write_seed_with_bridge(&config, &path, Some(&bridge)).unwrap();
        let before = contents(&path);
        let size = std::fs::metadata(&path).unwrap().len();
        let target = Uuid::from_u128(7);

        rebind_copy(&path, config.instance_id, target).unwrap();

        let after = contents(&path);
        let expected = String::from_utf8(before.user_data.to_vec())
            .unwrap()
            .replace(&config.instance_id.to_string(), &target.to_string());
        assert_eq!(after.user_data.as_slice(), expected.as_bytes());
        assert!(!expected.contains(&config.instance_id.to_string()));
        assert_eq!(seed_identity(&after.user_data).unwrap(), target);
        assert_eq!(after.meta_data, before.meta_data, "cloud-init would rerun");
        assert_eq!(after.network_config, before.network_config);
        assert_eq!(after.bridge, before.bridge);
        assert_eq!(after.checksums, before.checksums);
        assert_eq!(std::fs::metadata(&path).unwrap().len(), size);
        assert_eq!(
            std::fs::metadata(&path).unwrap().mode() & 0o777,
            0o600,
            "the seed holds a private key"
        );
        assert!(!directory.path().join("seed.img.partial").exists());
        assert!(!migrate(&path, target, OWNER, &bridge).unwrap());
    }

    #[test]
    fn a_copy_from_before_the_bridge_moves_with_its_new_id() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        write_seed(&config, &path).unwrap();
        let size = std::fs::metadata(&path).unwrap().len();
        let target = Uuid::from_u128(7);

        rebind_copy(&path, config.instance_id, target).unwrap();

        assert_eq!(std::fs::metadata(&path).unwrap().len(), size);
        assert!(!has_bridge(&path).unwrap());
        assert!(migrate(&path, target, OWNER, &sample_bridge_for_arm()).unwrap());
        let text = user_data_text(&path);
        assert!(text.contains(&format!("--instance {target} ")));
        assert!(!text.contains(&config.instance_id.to_string()));
    }

    #[test]
    fn a_copy_an_older_app_made_takes_the_new_id_too() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        write_seed(&config, &path).unwrap();
        let (older_copy, target) = (Uuid::from_u128(6), Uuid::from_u128(7));

        rebind_copy(&path, older_copy, target).unwrap();

        assert_eq!(seed_identity(&contents(&path).user_data).unwrap(), target);
        assert!(!user_data_text(&path).contains(&config.instance_id.to_string()));
    }

    #[test]
    fn a_copy_never_given_its_id_still_starts_as_itself() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        let bridge = sample_bridge_for_arm();
        write_seed_with_bridge(&config, &path, Some(&bridge)).unwrap();
        let older_copy = Uuid::from_u128(6);

        assert!(migrate(&path, older_copy, OWNER, &bridge).unwrap());

        assert!(user_data_text(&path).contains(&format!("--instance {older_copy} ")));
    }

    #[test]
    fn a_copy_of_a_copy_can_take_another_id() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        let bridge = sample_bridge_for_arm();
        write_seed_with_bridge(&config, &path, Some(&bridge)).unwrap();
        let (first, second) = (Uuid::from_u128(7), Uuid::from_u128(8));
        rebind_copy(&path, config.instance_id, first).unwrap();
        rebind_copy(&path, first, second).unwrap();
        assert_eq!(seed_identity(&contents(&path).user_data).unwrap(), second);
        assert!(!migrate(&path, second, OWNER, &bridge).unwrap());
    }

    #[test]
    fn a_seed_that_cannot_be_rebound_is_left_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        write_seed(&config, &path).unwrap();
        let source = config.instance_id;
        let bytes = std::fs::read(&path).unwrap();
        for (from, to) in [(source, source), (source, Uuid::nil())] {
            assert!(rebind_copy(&path, from, to).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }

        for user_data in [
            &b"not cloud-config"[..],
            b"#cloud-config\n{}",
            b"#cloud-config\n{\"write_files\":[]}",
            b"#cloud-config\n{\"write_files\":[{\"path\":\"/etc/cm/seed.json\",\"content\":\"{}\"}]}",
        ] {
            let other = directory.path().join("other.img");
            let _ = std::fs::remove_file(&other);
            fat::write_volume(
                &other,
                super::super::SEED_SIZE,
                VOLUME_LABEL,
                0x1234_5678,
                &[
                    ("meta-data", b"a"),
                    ("network-config", b"b"),
                    ("user-data", user_data),
                ],
            )
            .unwrap();
            let bytes = std::fs::read(&other).unwrap();
            assert!(rebind_copy(&other, source, Uuid::from_u128(7)).is_err());
            assert_eq!(std::fs::read(&other).unwrap(), bytes);
        }
    }

    #[test]
    fn a_seed_too_large_for_a_mac_is_left_untouched() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("seed.img");
        let config = sample_config();
        write_seed(&config, &path).unwrap();
        let file = OpenOptions::new().write(true).open(&path).unwrap();
        file.set_len(BRIDGE_ONLY_SEED_SIZE + 1).unwrap();
        assert!(rebind_copy(&path, config.instance_id, Uuid::from_u128(7)).is_err());
        assert_eq!(
            std::fs::metadata(&path).unwrap().len(),
            BRIDGE_ONLY_SEED_SIZE + 1
        );
    }

    use sha2::Digest;
    use std::os::unix::fs::MetadataExt;
}
