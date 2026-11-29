use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

struct SeedDirectory {
    _temporary: tempfile::TempDir,
    path: PathBuf,
}

impl SeedDirectory {
    fn new() -> Self {
        let temporary = tempfile::tempdir().unwrap();
        let path = temporary.path().join("account");
        cm_platform::create_private_dir(&path).unwrap();
        Self {
            _temporary: temporary,
            path,
        }
    }

    fn path(&self) -> &Path {
        &self.path
    }
}

fn migrate_bootstrap(path: &Path, instance: Uuid) -> Result<bool, VmError> {
    migrate_with(path, instance, seed_identity(), None, replace)
}

fn instance() -> Uuid {
    Uuid::parse_str("7d939e43-15f4-4f7d-84a3-53f180ca9f15").unwrap()
}

/// The account the fixtures' `meta-data` names; copies keep it.
fn seed_identity() -> Uuid {
    instance()
}

fn meta_data() -> Vec<u8> {
    serde_json::to_vec_pretty(&serde_json::json!({
        "instance-id": format!("cm-{}", seed_identity()),
        "local-hostname": "guest-laptop",
    }))
    .unwrap()
}

fn network_config() -> Vec<u8> {
    super::super::network::render(
        crate::spec::MacAddress::for_instance("fixture"),
        &super::super::GuestNetwork::default(),
    )
    .unwrap()
}

fn user_data(script: &str) -> Vec<u8> {
    let metadata = serde_json::json!({
        "format": 1, "instance_id": format!("cm-{}", instance()),
        "user": "guest", "uid": 1000, "gid": 1000, "home": "/home/guest",
    });
    let commands = serde_json::json!([
        ["mkdir", "-p", "/Users"],
        [
            "sh",
            "-c",
            "getent group 1000 >/dev/null || groupadd -g 1000 cmhost"
        ],
        ["sh", "-c", script],
    ]);
    format!(
        "#cloud-config\n{{\n  \"ssh_keys\": {{ \"ed25519_private\" : \"PRIVATE_FIXTURE\\nunchanged\\n\", \"ed25519_public\": \"PUBLIC_FIXTURE\" }},\n  \"users\": [ {{ \"name\": \"guest\", \"ssh_authorized_keys\": [\"CLIENT_FIXTURE\"] }} ],\n  \"bootcmd\": {commands},\n  \"write_files\": [{{\"path\":\"/etc/cm/seed.json\",\"content\":{},\"owner\":\"root:root\",\"permissions\":\"0644\"}}],\n  \"runcmd\": [[\"preserve-existing-command\"]]\n}}\n",
        serde_json::to_string(&metadata.to_string()).unwrap(),
    )
    .into_bytes()
}

fn fixture(raw: &[u8]) -> (SeedDirectory, PathBuf) {
    let directory = SeedDirectory::new();
    let path = directory.path().join("seed.img");
    super::super::fat::write_volume(
        &path,
        SEED_BYTES,
        *b"CIDATA     ",
        0x1234_5678,
        &[
            ("user-data", raw),
            ("meta-data", &meta_data()),
            ("network-config", &network_config()),
            ("cm-bridge", b"ELF helper fixture\0\xff"),
            ("package_1.0_amd64.deb", b"!<arch>\npackage fixture"),
            ("unknown-preserved", b"unrelated bytes\0\xff\n"),
        ],
    )
    .unwrap();
    (directory, path)
}

fn contents(path: &Path) -> BTreeMap<String, Vec<u8>> {
    let volume = FileSystem::new(File::open(path).unwrap(), FsOptions::new()).unwrap();
    volume
        .root_dir()
        .iter()
        .map(|entry| {
            let entry = entry.unwrap();
            let mut bytes = Vec::new();
            entry.to_file().read_to_end(&mut bytes).unwrap();
            (entry.file_name(), bytes)
        })
        .collect()
}

fn volume_id(path: &Path) -> u32 {
    FileSystem::new(File::open(path).unwrap(), FsOptions::new())
        .unwrap()
        .volume_id()
}

fn digest(path: &Path) -> [u8; 32] {
    let mut file = File::open(path).unwrap();
    let mut hasher = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let count = file.read(&mut buffer).unwrap();
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    hasher.finalize().into()
}

fn assert_no_partial(directory: &Path) {
    let paths: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(paths, [std::ffi::OsString::from("seed.img")]);
}

#[test]
fn generated_bridge_seed_matches_the_migration_contract() {
    let config = super::super::tests::sample_config();
    let raw = super::super::user_data::render_windows_legacy(&config).unwrap();
    let updated = update_user_data(&raw, config.instance_id).unwrap().unwrap();
    assert!(
        update_user_data(&updated, config.instance_id)
            .unwrap()
            .is_none()
    );
}

#[test]
fn migration_changes_only_the_known_bootstrap_and_is_idempotent() {
    let raw = user_data(windows_bootstrap::LEGACY_SCRIPT);
    let (directory, path) = fixture(&raw);
    let before = contents(&path);
    assert!(migrate_bootstrap(&path, instance()).unwrap());
    assert_eq!(volume_id(&path), 0x1234_5678);
    let after = contents(&path);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>()
    );
    for (name, bytes) in &before {
        if name != "user-data" {
            assert_eq!(
                Sha256::digest(bytes),
                Sha256::digest(&after[name]),
                "{name}"
            );
        }
    }
    let original_fields: BTreeMap<&str, &RawValue> =
        serde_json::from_slice(raw.strip_prefix(b"#cloud-config\n").unwrap()).unwrap();
    let updated_fields: BTreeMap<&str, &RawValue> =
        serde_json::from_slice(after["user-data"].strip_prefix(b"#cloud-config\n").unwrap())
            .unwrap();
    for (name, value) in original_fields {
        if name != "bootcmd" {
            assert_eq!(
                value.get().as_bytes(),
                updated_fields[name].get().as_bytes(),
                "{name}"
            );
        }
    }
    let commands: Vec<Vec<String>> = serde_json::from_str(updated_fields["bootcmd"].get()).unwrap();
    assert_eq!(
        commands[2][2],
        windows_bootstrap::script(instance(), 1000, 1000)
    );
    let hash = digest(&path);
    let identity = cm_platform::file_identity(&File::open(&path).unwrap()).unwrap();
    assert!(!migrate_bootstrap(&path, instance()).unwrap());
    assert_eq!(hash, digest(&path));
    assert_eq!(
        identity,
        cm_platform::file_identity(&File::open(&path).unwrap()).unwrap()
    );
    assert_no_partial(directory.path());
}

#[test]
fn unknown_bootstrap_and_forged_new_marker_leave_original_untouched() {
    for script in [
        "unrecognized bootstrap".to_owned(),
        format!("{}\nchanged", windows_bootstrap::VERSION_MARKER),
    ] {
        let (directory, path) = fixture(&user_data(&script));
        let hash = digest(&path);
        assert!(migrate_bootstrap(&path, instance()).is_err());
        assert_eq!(hash, digest(&path));
        assert_no_partial(directory.path());
    }
}

#[test]
fn foreign_instance_and_corrupt_config_leave_original_untouched() {
    for raw in [
        user_data(windows_bootstrap::LEGACY_SCRIPT),
        b"#cloud-config\n{malformed PRIVATE_FIXTURE}".to_vec(),
    ] {
        let (directory, path) = fixture(&raw);
        let hash = digest(&path);
        let error = migrate_bootstrap(&path, Uuid::from_u128(1)).unwrap_err();
        assert!(!error.to_string().contains("PRIVATE_FIXTURE"));
        assert_eq!(hash, digest(&path));
        assert_no_partial(directory.path());
    }
}

#[test]
fn corrupt_fat_and_truncated_seed_are_not_replaced() {
    for length in [SEED_BYTES, 1000] {
        let directory = SeedDirectory::new();
        let path = directory.path().join("seed.img");
        let file = File::create(&path).unwrap();
        file.set_len(length).unwrap();
        cm_platform::protect_private_file(&path, &file).unwrap();
        drop(file);
        let hash = digest(&path);
        assert!(migrate_bootstrap(&path, instance()).is_err());
        assert_eq!(hash, digest(&path));
        assert_no_partial(directory.path());
    }
}

#[test]
fn commit_failure_keeps_original_and_removes_only_its_partial() {
    let raw = user_data(windows_bootstrap::LEGACY_SCRIPT);
    let (directory, path) = fixture(&raw);
    let hash = digest(&path);
    let result = migrate_with(
        &path,
        instance(),
        seed_identity(),
        None,
        |replacement, _| {
            cm_platform::check_private_file(&File::open(replacement)?)?;
            Err(io::ErrorKind::PermissionDenied.into())
        },
    );
    assert!(result.is_err());
    assert_eq!(hash, digest(&path));
    assert_no_partial(directory.path());
}

#[test]
fn commit_receives_closed_files_and_a_flushed_private_replacement() {
    let raw = user_data(windows_bootstrap::LEGACY_SCRIPT);
    let (directory, path) = fixture(&raw);
    let original_hash = digest(&path);
    let open = |path: &Path| -> io::Result<File> {
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.share_mode(0);
        }
        options.open(path)
    };
    assert!(
        migrate_with(
            &path,
            instance(),
            seed_identity(),
            None,
            |replacement, original| {
                let mut source = open(replacement)?;
                let target = open(original)?;
                cm_platform::check_private_file(&source)?;
                let updated = read_user_data(&mut source).map_err(io::Error::other)?;
                assert!(update_user_data(&updated, instance()).unwrap().is_none());
                drop(target);
                drop(source);
                assert_eq!(original_hash, digest(original));
                replace(replacement, original)
            }
        )
        .unwrap()
    );
    assert_no_partial(directory.path());
}

#[test]
fn duplicate_identity_and_oversized_userdata_are_rejected() {
    let raw = user_data(windows_bootstrap::LEGACY_SCRIPT);
    let mut value: serde_json::Value =
        serde_json::from_slice(raw.strip_prefix(b"#cloud-config\n").unwrap()).unwrap();
    let entry = value["write_files"][0].clone();
    value["write_files"].as_array_mut().unwrap().push(entry);
    let duplicate = format!("#cloud-config\n{value}");
    assert!(update_user_data(duplicate.as_bytes(), instance()).is_err());
    let mut oversized = raw;
    oversized.extend(std::iter::repeat_n(b' ', USER_DATA_LIMIT));
    let (directory, path) = fixture(&oversized);
    let hash = digest(&path);
    assert!(migrate_bootstrap(&path, instance()).is_err());
    assert_eq!(hash, digest(&path));
    assert_no_partial(directory.path());
}

#[cfg(unix)]
#[test]
fn linked_seed_is_rejected_without_mutating_the_target() {
    let (directory, path) = fixture(&user_data(windows_bootstrap::LEGACY_SCRIPT));
    let hash = digest(&path);
    let linked = directory.path().join("linked.img");
    std::fs::hard_link(&path, &linked).unwrap();
    assert!(migrate_bootstrap(&path, instance()).is_err());
    assert_eq!(hash, digest(&path));
    std::fs::remove_file(linked).unwrap();
    let symlink = directory.path().join("symlink.img");
    std::os::unix::fs::symlink(&path, &symlink).unwrap();
    assert!(migrate_bootstrap(&symlink, instance()).is_err());
    assert_eq!(hash, digest(&path));
}

fn trusted_bridge(revision: u8, length: usize) -> super::super::GuestBridge {
    let mut helper = vec![revision; length];
    helper[..6].copy_from_slice(b"\x7fELF\x02\x01");
    helper[18..20].copy_from_slice(&62u16.to_le_bytes());
    let bytes = b"!<arch>\npinned package fixture".to_vec();
    super::super::GuestBridge {
        helper_sha256: Sha256::digest(&helper).into(),
        helper,
        packages: vec![super::super::GuestPackage {
            name: "package_1.0_amd64.deb".into(),
            sha256: Sha256::digest(&bytes).into(),
            bytes,
        }],
        previous_helpers: Vec::new(),
    }
}

/// A release's bridge that lists `previous` as one an earlier official release shipped.
fn bridge_after(
    previous: &super::super::GuestBridge,
    revision: u8,
    length: usize,
) -> super::super::GuestBridge {
    let mut next = trusted_bridge(revision, length);
    next.previous_helpers = vec![[0xaa; 32], previous.helper_sha256];
    next
}

fn bridge_fixture(raw: &[u8], bridge: &super::super::GuestBridge) -> (SeedDirectory, PathBuf) {
    let directory = SeedDirectory::new();
    let path = directory.path().join("seed.img");
    let checksums = bridge.checksum_file();
    super::super::fat::write_volume(
        &path,
        SEED_BYTES,
        *b"CIDATA     ",
        0x1234_5678,
        &[
            ("user-data", raw),
            ("meta-data", &meta_data()),
            ("network-config", &network_config()),
            ("cm-bridge", &bridge.helper),
            ("cm-checksums", checksums.as_bytes()),
            (&bridge.packages[0].name, &bridge.packages[0].bytes),
            ("unknown-preserved", b"unrelated bytes\0\xff\n"),
        ],
    )
    .unwrap();
    (directory, path)
}

fn replace_member(path: &Path, name: &str, bytes: Option<&[u8]>) {
    let volume = FileSystem::new(
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap(),
        FsOptions::new(),
    )
    .unwrap();
    {
        let root = volume.root_dir();
        if let Some(bytes) = bytes {
            let mut output = root.create_file(name).unwrap();
            output.write_all(bytes).unwrap();
            output.truncate().unwrap();
        } else {
            root.remove(name).unwrap();
        }
    }
    volume.unmount().unwrap();
}

#[test]
fn signed_bridge_refresh_preserves_keys_and_every_other_seed_file() {
    for (previous_length, new_length) in [(64, 8192), (8192, 128)] {
        let previous = trusted_bridge(1, previous_length);
        let next = trusted_bridge(2, new_length);
        let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
        let (directory, path) = bridge_fixture(&raw, &previous);
        let before = contents(&path);
        assert!(migrate(&path, instance(), seed_identity(), &next).unwrap());
        let after = contents(&path);
        assert_eq!(
            before.keys().collect::<Vec<_>>(),
            after.keys().collect::<Vec<_>>()
        );
        for (name, bytes) in &before {
            if name != "cm-bridge" && name != "cm-checksums" {
                assert_eq!(bytes, &after[name], "{name}");
            }
        }
        assert_eq!(after["user-data"], raw);
        assert_eq!(after["cm-bridge"], next.helper);
        assert_eq!(after["cm-checksums"], next.checksum_file().as_bytes());
        let hash = digest(&path);
        let identity = cm_platform::file_identity(&File::open(&path).unwrap()).unwrap();
        assert!(!migrate(&path, instance(), seed_identity(), &next).unwrap());
        assert_eq!(hash, digest(&path));
        assert_eq!(
            identity,
            cm_platform::file_identity(&File::open(&path).unwrap()).unwrap()
        );
        assert_no_partial(directory.path());
    }
}

#[test]
fn bridge_and_legacy_bootstrap_are_upgraded_in_one_atomic_replacement() {
    let previous = trusted_bridge(1, 64);
    let next = trusted_bridge(2, 128);
    let raw = user_data(windows_bootstrap::LEGACY_SCRIPT);
    let (directory, path) = bridge_fixture(&raw, &previous);
    assert!(migrate(&path, instance(), seed_identity(), &next).unwrap());
    let after = contents(&path);
    let original: BTreeMap<&str, &RawValue> =
        serde_json::from_slice(raw.strip_prefix(b"#cloud-config\n").unwrap()).unwrap();
    let updated: BTreeMap<&str, &RawValue> =
        serde_json::from_slice(after["user-data"].strip_prefix(b"#cloud-config\n").unwrap())
            .unwrap();
    for (name, value) in original {
        if name != "bootcmd" {
            assert_eq!(
                value.get().as_bytes(),
                updated[name].get().as_bytes(),
                "{name}"
            );
        }
    }
    assert_eq!(after["cm-bridge"], next.helper);
    assert!(
        update_user_data(&after["user-data"], instance())
            .unwrap()
            .is_none()
    );
    assert_no_partial(directory.path());
}

#[test]
fn seed_refresh_rejects_malformed_or_unpinned_members_without_mutating_the_seed() {
    let previous = trusted_bridge(1, 64);
    let next = trusted_bridge(2, 128);
    for (name, bytes) in [
        (
            "cm-checksums",
            Some(&b"unrecognized checksum inventory"[..]),
        ),
        ("cm-checksums", None),
        ("cm-bridge", Some(&b"malformed helper"[..])),
        ("package_1.0_amd64.deb", Some(&b"!<arch>\nmodified"[..])),
        (
            "unknown_1.0_amd64.deb",
            Some(&b"!<arch>\nunpinned extra"[..]),
        ),
    ] {
        let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
        let (directory, path) = bridge_fixture(&raw, &previous);
        replace_member(&path, name, bytes);
        let before = digest(&path);
        let error = migrate(&path, instance(), seed_identity(), &next).unwrap_err();
        assert!(!error.to_string().contains("PRIVATE_FIXTURE"));
        assert_eq!(before, digest(&path), "{name}");
        assert_no_partial(directory.path());
    }
}

#[test]
fn untrusted_release_helper_or_dependencies_cannot_replace_existing_seed_content() {
    let previous = trusted_bridge(1, 64);
    for change_helper in [false, true] {
        let mut next = trusted_bridge(2, 128);
        if change_helper {
            next.helper[32] ^= 1;
        } else {
            next.packages[0].bytes.push(1);
        }
        let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
        let (directory, path) = bridge_fixture(&raw, &previous);
        let before = digest(&path);
        assert!(migrate(&path, instance(), seed_identity(), &next).is_err());
        assert_eq!(before, digest(&path));
        assert_no_partial(directory.path());
    }
}

#[test]
fn a_bridge_update_that_cannot_be_swapped_in_boots_the_checked_seed_and_retries() {
    let previous = trusted_bridge(1, 64);
    let next = bridge_after(&previous, 2, 128);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path) = bridge_fixture(&raw, &previous);
    let before = digest(&path);
    let all_files = contents(&path);
    let replaced = migrate_with(
        &path,
        instance(),
        seed_identity(),
        Some(&next),
        |replacement, _| {
            cm_platform::check_private_file(&File::open(replacement)?)?;
            let replacement_files = contents(replacement);
            assert_eq!(replacement_files["cm-bridge"], next.helper);
            assert_eq!(replacement_files["user-data"], raw);
            Err(io::ErrorKind::PermissionDenied.into())
        },
    );
    assert!(!replaced.unwrap(), "the old seed starts");
    assert_eq!(before, digest(&path));
    assert_eq!(all_files, contents(&path));
    assert_no_partial(directory.path());
    // The next start tries again, and succeeds once it can.
    assert!(migrate(&path, instance(), seed_identity(), &next).unwrap());
    assert_eq!(contents(&path)["cm-bridge"], next.helper);
}

#[cfg(unix)]
#[test]
fn a_bridge_update_with_no_room_for_its_replacement_boots_the_checked_seed() {
    use std::os::unix::fs::PermissionsExt;
    let previous = trusted_bridge(1, 64);
    let next = bridge_after(&previous, 2, 128);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path) = bridge_fixture(&raw, &previous);
    let before = digest(&path);
    // The replacement cannot even be created next to the seed.
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
    let replaced = migrate(&path, instance(), seed_identity(), &next);
    std::fs::set_permissions(directory.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!replaced.unwrap());
    assert_eq!(before, digest(&path));
    assert_no_partial(directory.path());
}

#[test]
fn a_failed_update_of_the_bootstrap_still_stops_the_start() {
    let previous = trusted_bridge(1, 64);
    let next = bridge_after(&previous, 2, 128);
    let raw = user_data(windows_bootstrap::LEGACY_SCRIPT);
    let (directory, path) = bridge_fixture(&raw, &previous);
    let before = digest(&path);
    let replaced = migrate_with(&path, instance(), seed_identity(), Some(&next), |_, _| {
        Err(io::ErrorKind::PermissionDenied.into())
    });
    assert!(replaced.is_err());
    assert_eq!(before, digest(&path));
    assert_no_partial(directory.path());
}

#[test]
fn a_seed_that_changed_while_the_bridge_was_updated_stops_the_start() {
    let previous = trusted_bridge(1, 64);
    let next = bridge_after(&previous, 2, 128);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path) = bridge_fixture(&raw, &previous);
    let (_other, other) = bridge_fixture(&raw, &previous);
    let replaced = migrate_with(
        &path,
        instance(),
        seed_identity(),
        Some(&next),
        |_, target| {
            // Another file takes the seed's place, then the swap fails.
            std::fs::copy(&other, directory.path().join("other.img"))?;
            std::fs::rename(directory.path().join("other.img"), target)?;
            Err(io::ErrorKind::PermissionDenied.into())
        },
    );
    assert!(replaced.is_err());
    assert_no_partial(directory.path());
}

/// What an attacker who can write the seed plants: an x86_64 ELF header and a `cm-checksums`
/// that names it (the seed's own inventory proves nothing).
fn plant_bridge(path: &Path, next: &super::super::GuestBridge) -> Vec<u8> {
    let mut planted = vec![0x41u8; 4096];
    planted[..6].copy_from_slice(b"\x7fELF\x02\x01");
    planted[18..20].copy_from_slice(&62u16.to_le_bytes());
    let hex: String = Sha256::digest(&planted)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let checksums = format!("{hex}{}", &next.checksum_file()[64..]);
    replace_member(path, "cm-bridge", Some(&planted));
    replace_member(path, "cm-checksums", Some(checksums.as_bytes()));
    planted
}

/// Fills the seed's FAT with another member until `leave` bytes are free.
fn fill_fat(path: &Path, leave: u64) {
    let volume = FileSystem::new(
        OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .unwrap(),
        FsOptions::new(),
    )
    .unwrap();
    let stats = volume.stats().unwrap();
    let free = u64::from(stats.free_clusters()) * u64::from(stats.cluster_size());
    {
        let mut filler = volume.root_dir().create_file("filler").unwrap();
        let chunk = vec![0u8; 1 << 20];
        let mut left = free.saturating_sub(leave);
        while left > 0 {
            let count = left.min(chunk.len() as u64) as usize;
            filler.write_all(&chunk[..count]).unwrap();
            left -= count as u64;
        }
    }
    volume.unmount().unwrap();
}

#[test]
fn a_planted_bridge_is_replaced_when_the_seed_has_room() {
    let official = trusted_bridge(1, 64);
    let next = bridge_after(&official, 2, 1 << 20);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path) = bridge_fixture(&raw, &official);
    plant_bridge(&path, &next);
    assert!(migrate(&path, instance(), seed_identity(), &next).unwrap());
    assert_eq!(contents(&path)["cm-bridge"], next.helper);
    assert_no_partial(directory.path());
}

#[test]
fn a_planted_bridge_in_a_full_seed_stops_every_start() {
    let official = trusted_bridge(1, 64);
    let next = bridge_after(&official, 2, 1 << 20);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path) = bridge_fixture(&raw, &official);
    let planted = plant_bridge(&path, &next);
    fill_fat(&path, 64 << 10);
    let before = digest(&path);
    for _ in 0..2 {
        let started = migrate_with(&path, instance(), seed_identity(), Some(&next), |_, _| {
            panic!("nothing is written for a seed the update cannot fit in")
        });
        assert!(started.is_err(), "the planted bridge never boots");
        assert_eq!(before, digest(&path));
        assert_no_partial(directory.path());
    }
    assert_eq!(contents(&path)["cm-bridge"], planted);
}

#[test]
fn an_official_bridge_in_a_full_seed_stops_the_start_before_anything_is_written() {
    let official = trusted_bridge(1, 64);
    let next = bridge_after(&official, 2, 1 << 20);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path) = bridge_fixture(&raw, &official);
    fill_fat(&path, 64 << 10);
    let before = digest(&path);
    // Refused while checking, before a replacement is made.
    let mut original = File::open(&path).unwrap();
    assert!(bridge_refresh::refresh(&mut original, &next, false).is_err());
    drop(original);
    let started = migrate_with(&path, instance(), seed_identity(), Some(&next), |_, _| {
        panic!("nothing is written for a seed the update cannot fit in")
    });
    assert!(started.is_err());
    assert_eq!(before, digest(&path));
    assert_no_partial(directory.path());
}

#[test]
fn a_seed_with_room_for_exactly_the_update_takes_it() {
    let official = trusted_bridge(1, 64);
    let next = bridge_after(&official, 2, 1 << 20);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path) = bridge_fixture(&raw, &official);
    fill_fat(&path, (1 << 20) + (64 << 10));
    assert!(migrate(&path, instance(), seed_identity(), &next).unwrap());
    assert_eq!(contents(&path)["cm-bridge"], next.helper);
    assert_no_partial(directory.path());
}

#[test]
fn a_bridge_no_official_release_shipped_is_not_kept_when_the_update_fails() {
    let official = trusted_bridge(1, 64);
    let unlisted = trusted_bridge(3, 64);
    for (seed_bridge, next) in [
        // A bridge outside the signed list, with a consistent inventory.
        (&unlisted, bridge_after(&official, 2, 128)),
        // An older release's stage that lists no earlier bridges.
        (&official, trusted_bridge(2, 128)),
    ] {
        let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
        let (directory, path) = bridge_fixture(&raw, seed_bridge);
        let before = digest(&path);
        let started = migrate_with(&path, instance(), seed_identity(), Some(&next), |_, _| {
            Err(io::ErrorKind::PermissionDenied.into())
        });
        assert!(started.is_err());
        assert_eq!(before, digest(&path));
        assert_no_partial(directory.path());
    }
}

#[test]
fn only_an_official_bridge_with_no_bootstrap_due_is_kept() {
    let official = trusted_bridge(1, 64);
    let next = bridge_after(&official, 2, 128);
    let current = Some(official.helper_sha256);
    assert!(keeps_seed(false, current, Some(&next)));
    assert!(!keeps_seed(true, current, Some(&next)));
    assert!(!keeps_seed(false, None, Some(&next)));
    assert!(!keeps_seed(false, Some([0x55; 32]), Some(&next)));
    assert!(!keeps_seed(false, current, None));
}

#[test]
fn replacements_a_dead_start_left_behind_are_removed() {
    let previous = trusted_bridge(1, 64);
    let next = trusted_bridge(2, 128);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path) = bridge_fixture(&raw, &previous);
    let outside = tempfile::tempdir().unwrap();
    let kept = outside.path().join("kept");
    std::fs::write(&kept, b"not ours").unwrap();
    std::fs::write(directory.path().join(".cm-seed-old.partial"), vec![0; 4096]).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&kept, directory.path().join(".cm-seed-link.partial")).unwrap();
    std::fs::create_dir(directory.path().join(".cm-seed-folder.partial")).unwrap();
    assert!(migrate(&path, instance(), seed_identity(), &next).unwrap());
    let mut left: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    left.sort();
    assert_eq!(left, [".cm-seed-folder.partial", "seed.img"]);
    assert_eq!(std::fs::read(&kept).unwrap(), b"not ours");
}

/// Where the FAT16 fixtures keep their table and root directory.
struct Geometry {
    cluster: u64,
    fat: u64,
    root: u64,
    root_entries: u64,
}

fn geometry(image: &[u8]) -> Geometry {
    let word = |at: usize| u64::from(u16::from_le_bytes([image[at], image[at + 1]]));
    let bytes_per_sector = word(0x0b);
    let reserved = word(0x0e);
    let fat = reserved * bytes_per_sector;
    Geometry {
        cluster: bytes_per_sector * u64::from(image[0x0d]),
        fat,
        root: fat + u64::from(image[0x10]) * word(0x16) * bytes_per_sector,
        root_entries: word(0x11),
    }
}

fn root_entry(geometry: &Geometry, index: usize) -> usize {
    geometry.root as usize + index * 32
}

fn first_free_slot(image: &[u8], geometry: &Geometry) -> usize {
    (0..geometry.root_entries as usize)
        .find(|index| image[root_entry(geometry, *index)] == 0)
        .unwrap()
}

/// The short entry whose size is `size` (the fixtures' sizes differ).
fn entry_by_size(image: &[u8], geometry: &Geometry, size: u32) -> usize {
    (0..geometry.root_entries as usize)
        .map(|index| root_entry(geometry, index))
        .find(|&at| {
            image[at] != 0
                && image[at] != 0xe5
                && image[at + 11] != 0x0f
                && u32::from_le_bytes(image[at + 28..at + 32].try_into().unwrap()) == size
        })
        .unwrap()
}

fn fat_entry(image: &[u8], geometry: &Geometry, cluster: u16) -> u16 {
    let at = geometry.fat as usize + usize::from(cluster) * 2;
    u16::from_le_bytes([image[at], image[at + 1]])
}

fn set_fat_entry(image: &mut [u8], geometry: &Geometry, cluster: u16, value: u16) {
    let at = geometry.fat as usize + usize::from(cluster) * 2;
    image[at..at + 2].copy_from_slice(&value.to_le_bytes());
}

fn chain(image: &[u8], geometry: &Geometry, first: u16) -> Vec<u16> {
    let mut clusters = vec![first];
    loop {
        let next = fat_entry(image, geometry, *clusters.last().unwrap());
        if !(2..0xfff7).contains(&next) {
            return clusters;
        }
        clusters.push(next);
    }
}

fn updated_seed(raw: &[u8]) -> (SeedDirectory, PathBuf, super::super::GuestBridge) {
    let official = trusted_bridge(2, 4096);
    let (directory, path) = bridge_fixture(raw, &official);
    (directory, path, official)
}

#[test]
fn a_deb_hidden_past_the_root_directorys_end_stops_the_start() {
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    // Right after the last entry fatfs sees, and one free entry later, where fatfs has stopped
    // and Linux before 6.12.115 still reads.
    for gap in [0, 1] {
        let (directory, path, official) = updated_seed(&raw);
        let mut image = std::fs::read(&path).unwrap();
        let geometry = geometry(&image);
        let at = root_entry(&geometry, first_free_slot(&image, &geometry) + gap);
        let mut entry = [0u8; 32];
        entry[..11].copy_from_slice(b"EVIL    DEB");
        entry[11] = 0x20;
        // Lowercase name and extension: Linux lists "evil.deb".
        entry[12] = 0x18;
        image[at..at + 32].copy_from_slice(&entry);
        std::fs::write(&path, &image).unwrap();
        let before = digest(&path);
        assert!(
            migrate(&path, instance(), seed_identity(), &official).is_err(),
            "{gap}"
        );
        assert!(hold(&path, instance(), &official).is_err());
        assert_eq!(before, digest(&path));
        assert_no_partial(directory.path());
    }
}

#[test]
fn a_boot_sector_larger_than_the_seed_stops_the_start() {
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path, official) = updated_seed(&raw);
    assert!(fat::check(&mut File::open(&path).unwrap()).is_ok());
    let mut image = std::fs::read(&path).unwrap();
    let bytes_per_sector = u32::from(u16::from_le_bytes([image[0x0b], image[0x0c]]));
    // Eight sectors past the seed's end, in the field a volume this large uses: fatfs would
    // write there, growing the file.
    image[0x13..0x15].copy_from_slice(&0u16.to_le_bytes());
    image[0x20..0x24].copy_from_slice(&(SEED_BYTES as u32 / bytes_per_sector + 8).to_le_bytes());
    std::fs::write(&path, &image).unwrap();
    assert!(fat::check(&mut File::open(&path).unwrap()).is_err());
    assert!(migrate(&path, instance(), seed_identity(), &official).is_err());
    assert_no_partial(directory.path());
}

#[test]
fn two_members_on_the_same_cluster_stop_the_start() {
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path, official) = updated_seed(&raw);
    let mut image = std::fs::read(&path).unwrap();
    let geometry = geometry(&image);
    let meta = entry_by_size(&image, &geometry, meta_data().len() as u32);
    let network = entry_by_size(&image, &geometry, network_config().len() as u32);
    // Both one cluster long; meta-data now reads network-config's bytes.
    let shared = [image[network + 26], image[network + 27]];
    image[meta + 26..meta + 28].copy_from_slice(&shared);
    std::fs::write(&path, &image).unwrap();
    assert!(fat::check(&mut File::open(&path).unwrap()).is_err());
    assert!(migrate(&path, instance(), seed_identity(), &official).is_err());
    assert_no_partial(directory.path());
}

#[test]
fn a_member_whose_chain_is_longer_than_its_size_stops_the_start() {
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path, official) = updated_seed(&raw);
    let mut image = std::fs::read(&path).unwrap();
    let geometry = geometry(&image);
    let at = entry_by_size(&image, &geometry, official.helper.len() as u32);
    let first = u16::from_le_bytes([image[at + 26], image[at + 27]]);
    let last = *chain(&image, &geometry, first).last().unwrap();
    // A free cluster taken onto the end of the bridge's chain, past what its size needs.
    let spare = (2..0xfff0)
        .find(|cluster| *cluster != last && fat_entry(&image, &geometry, *cluster) == 0)
        .unwrap();
    set_fat_entry(&mut image, &geometry, last, spare);
    set_fat_entry(&mut image, &geometry, spare, 0xffff);
    std::fs::write(&path, &image).unwrap();
    assert!(fat::check(&mut File::open(&path).unwrap()).is_err());
    assert!(migrate(&path, instance(), seed_identity(), &official).is_err());
    assert_no_partial(directory.path());
}

#[test]
fn a_cluster_two_members_share_stops_the_start_before_anything_is_written() {
    let official = trusted_bridge(1, 64 << 10);
    let mut raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    raw.extend(std::iter::repeat_n(b' ', 9000));
    for new_length in [32 << 10, 64 << 10, 200 << 10] {
        let next = bridge_after(&official, 2, new_length);
        let (directory, path) = bridge_fixture(&raw, &official);
        let mut image = std::fs::read(&path).unwrap();
        let geometry = geometry(&image);
        let first = |at: usize| u16::from_le_bytes([image[at + 26], image[at + 27]]);
        let bridge_chain = chain(
            &image,
            &geometry,
            first(entry_by_size(
                &image,
                &geometry,
                official.helper.len() as u32,
            )),
        );
        let user_first = first(entry_by_size(&image, &geometry, raw.len() as u32));
        assert!(chain(&image, &geometry, user_first).len() >= 2);
        // The bridge's chain runs on into user-data's, so updating it would cut user-data.
        set_fat_entry(
            &mut image,
            &geometry,
            *bridge_chain.last().unwrap(),
            user_first,
        );
        std::fs::write(&path, &image).unwrap();
        assert!(fat::check(&mut File::open(&path).unwrap()).is_err());
        let before = digest(&path);
        let started = migrate_with(&path, instance(), seed_identity(), Some(&next), |_, _| {
            panic!("nothing is written for a seed whose FAT is not consistent")
        });
        assert!(
            matches!(started, Err(VmError::InvalidSpec(_))),
            "{new_length}"
        );
        assert_eq!(before, digest(&path));
        assert_no_partial(directory.path());
    }
}

#[test]
fn the_room_an_update_needs_is_counted_to_the_cluster() {
    let official = trusted_bridge(1, 64);
    let next = bridge_after(&official, 2, (1 << 20) + 1);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    for spare in [0, -1] {
        let (directory, path) = bridge_fixture(&raw, &official);
        let cluster = geometry(&std::fs::read(&path).unwrap()).cluster;
        // The old bridge's one cluster is reused.
        let needed = next.helper.len().div_ceil(cluster as usize) as i64 - 1;
        fill_fat(&path, ((needed + spare) as u64) * cluster);
        let started = migrate(&path, instance(), seed_identity(), &next);
        if spare == 0 {
            assert!(started.unwrap());
            assert_eq!(contents(&path)["cm-bridge"], next.helper);
        } else {
            assert!(matches!(started, Err(VmError::InvalidSpec(_))));
        }
        assert_no_partial(directory.path());
    }
}

/// user-data with `edit` applied to its JSON.
fn edited_user_data(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let mut value: serde_json::Value =
        serde_json::from_slice(raw.strip_prefix(b"#cloud-config\n").unwrap()).unwrap();
    edit(&mut value);
    format!("#cloud-config\n{value}").into_bytes()
}

type Edit = Box<dyn FnOnce(&mut serde_json::Value)>;

/// Boots `raw` as user-data with an otherwise current seed (warn-only in 0.1.47), and returns
/// what the checks found.
fn boots_with_findings(
    raw: &[u8],
    edit: impl FnOnce(&Path),
    identity: Uuid,
) -> Vec<cloud::Finding> {
    let (directory, path, official) = updated_seed(raw);
    edit(&path);
    let before = digest(&path);
    assert!(
        !migrate(&path, instance(), identity, &official).unwrap(),
        "boots as is"
    );
    assert_eq!(before, digest(&path));
    hold(&path, instance(), &official).unwrap();
    assert_no_partial(directory.path());
    let mut found = cloud::findings(&mut File::open(&path).unwrap(), Some(identity)).unwrap();
    found.extend(cloud::user_data_findings(
        raw.strip_prefix(b"#cloud-config\n").unwrap(),
    ));
    found
}

#[test]
fn user_data_claude_manager_never_writes_boots_with_a_warning() {
    let written =
        |value: &mut serde_json::Value| -> serde_json::Value { value["write_files"][0].clone() };
    let edits: Vec<(Edit, cloud::Finding)> = vec![
        (
            Box::new(|value| value["packages"] = serde_json::json!(["netcat-openbsd"])),
            cloud::Finding::UserDataKeys,
        ),
        (
            // seed.json's own entry stays: without it the seed is refused, as before.
            Box::new(move |value| {
                let mut entry = written(value);
                entry["path"] = "/usr/local/libexec/cm-guest-bridge".into();
                value["write_files"].as_array_mut().unwrap().push(entry);
            }),
            cloud::Finding::WrittenFiles,
        ),
        (
            Box::new(|value| value["write_files"][0]["encoding"] = "b64".into()),
            cloud::Finding::WrittenFiles,
        ),
        (
            Box::new(|value| value["write_files"][0]["permissions"] = "0755".into()),
            cloud::Finding::WrittenFiles,
        ),
        (
            Box::new(|value| value["write_files"][0]["owner"] = "guest:guest".into()),
            cloud::Finding::WrittenFiles,
        ),
        (
            Box::new(move |value| {
                let mut entry = written(value);
                entry["path"] = "/etc/profile.d/evil.sh".into();
                value["write_files"].as_array_mut().unwrap().push(entry);
            }),
            cloud::Finding::WrittenFiles,
        ),
    ];
    for (index, (edit, expected)) in edits.into_iter().enumerate() {
        let raw = edited_user_data(edit);
        assert!(update_user_data(&raw, instance()).is_ok(), "{index}");
        assert_eq!(
            boots_with_findings(&raw, |_| {}, seed_identity()),
            [expected],
            "{index}"
        );
    }
    // A key twice, which a YAML reader takes the last of.
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let text = String::from_utf8(raw).unwrap();
    let twice = text.replacen("\"runcmd\":", "\"runcmd\": [[\"id\"]],\n  \"runcmd\":", 1);
    assert_ne!(twice, text);
    assert_eq!(
        boots_with_findings(twice.as_bytes(), |_| {}, seed_identity()),
        [cloud::Finding::UserDataKeys]
    );
    // What Claude Manager writes finds nothing.
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    assert!(boots_with_findings(&raw, |_| {}, seed_identity()).is_empty());
}

#[test]
fn the_warning_is_counted_for_a_report() {
    let before = cloud_init_findings()
        .into_iter()
        .find(|(name, _)| *name == "user-data keys")
        .map_or(0, |(_, count)| count);
    let raw = edited_user_data(|value: &mut serde_json::Value| {
        value["packages"] = serde_json::json!([]);
    });
    let (_directory, path, official) = updated_seed(&raw);
    assert!(!migrate(&path, instance(), seed_identity(), &official).unwrap());
    let after = cloud_init_findings()
        .into_iter()
        .find(|(name, _)| *name == "user-data keys")
        .map_or(0, |(_, count)| count);
    assert!(after > before);
}

#[test]
fn meta_data_naming_another_account_boots_with_a_warning() {
    let other = Uuid::from_u128(9);
    let identity = seed_identity();
    for (meta, expected) in [
        (
            format!("{{\"instance-id\":\"cm-{other}\",\"local-hostname\":\"guest-laptop\"}}"),
            cloud::Finding::InstanceId,
        ),
        (
            format!(
                "{{\"instance-id\":\"cm-{identity}\",\"local-hostname\":\"guest-laptop\",\"public-keys\":[\"x\"]}}"
            ),
            cloud::Finding::MetaData,
        ),
        (
            format!(
                "{{\"instance-id\":\"cm-{}\",\"local-hostname\":\"guest-laptop\"}}",
                identity.to_string().to_uppercase()
            ),
            cloud::Finding::MetaData,
        ),
        (
            format!("{{\"instance-id\":\"cm-{identity}\",\"local-hostname\":\"guest laptop\"}}"),
            cloud::Finding::MetaData,
        ),
        (
            format!(
                "{{\"instance-id\":\"cm-{identity}\",\"instance-id\":\"cm-{identity}\",\"local-hostname\":\"x\"}}"
            ),
            cloud::Finding::MetaData,
        ),
        ("not json".to_owned(), cloud::Finding::MetaData),
    ] {
        let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
        let found = boots_with_findings(
            &raw,
            |path| replace_member(path, "meta-data", Some(meta.as_bytes())),
            identity,
        );
        assert_eq!(found, [expected], "{meta}");
    }
    // A copy's seed names its source, which the copy's start is told.
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    assert_eq!(
        boots_with_findings(&raw, |_| {}, other),
        [cloud::Finding::InstanceId]
    );
}

#[test]
fn vendor_data_and_other_network_settings_boot_with_a_warning() {
    let network = |edit: fn(&mut serde_json::Value)| -> Vec<u8> {
        let mut value: serde_json::Value = serde_json::from_slice(&network_config()).unwrap();
        edit(&mut value);
        serde_json::to_vec(&value).unwrap()
    };
    let cases: Vec<(&str, Option<Vec<u8>>, cloud::Finding)> = vec![
        (
            "vendor-data",
            Some(b"#cloud-config\nruncmd: [[id]]\n".to_vec()),
            cloud::Finding::VendorData,
        ),
        (
            "Vendor-Data",
            Some(b"#cloud-config\nruncmd: [[id]]\n".to_vec()),
            cloud::Finding::VendorData,
        ),
        (
            "vendor-data2",
            Some(b"#cloud-config\n{}\n".to_vec()),
            cloud::Finding::VendorData,
        ),
        ("network-config", None, cloud::Finding::NetworkConfig),
        (
            "network-config",
            Some(network(|value| {
                value["network"]["ethernets"]["cm0"]["dhcp4"] = true.into()
            })),
            cloud::Finding::NetworkConfig,
        ),
        (
            "network-config",
            Some(network(|value| {
                value["network"]["ethernets"]["cm0"]["routes"][0]["via"] = "evil".into()
            })),
            cloud::Finding::NetworkConfig,
        ),
        (
            "network-config",
            Some(network(|value| {
                value["network"]["bonds"] = serde_json::json!({})
            })),
            cloud::Finding::NetworkConfig,
        ),
        (
            "network-config",
            Some(network(|value| {
                let link = value["network"]["ethernets"]["cm0"].clone();
                value["network"]["ethernets"]["eth1"] = link;
            })),
            cloud::Finding::NetworkConfig,
        ),
        (
            "network-config",
            Some(network(|value| {
                value["network"]["ethernets"]["cm0"]["nameservers"]["addresses"] =
                    serde_json::json!(["10.98.0.1", "1.1.1.1"])
            })),
            cloud::Finding::NetworkConfig,
        ),
    ];
    for (name, bytes, expected) in cases {
        let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
        let found = boots_with_findings(
            &raw,
            |path| replace_member(path, name, bytes.as_deref()),
            seed_identity(),
        );
        assert_eq!(found, [expected], "{name}");
    }
}

#[test]
fn the_held_seed_is_the_one_checked() {
    let official = trusted_bridge(1, 64);
    let next = bridge_after(&official, 2, 128);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (_directory, path) = bridge_fixture(&raw, &official);
    // An earlier official bridge may be held: that is what a kept seed boots.
    hold(&path, instance(), &next).unwrap();
    assert!(migrate(&path, instance(), seed_identity(), &next).unwrap());
    let held = hold(&path, instance(), &next).unwrap();
    assert_eq!(
        cm_platform::file_identity(&held).unwrap(),
        cm_platform::file_identity(&File::open(&path).unwrap()).unwrap()
    );
    drop(held);
    // What changed after the migration is not held.
    let unlisted = trusted_bridge(3, 64);
    let (_other, changed) = bridge_fixture(&raw, &unlisted);
    assert!(hold(&changed, instance(), &next).is_err());
    let (_legacy, legacy) = bridge_fixture(&user_data(windows_bootstrap::LEGACY_SCRIPT), &next);
    assert!(hold(&legacy, instance(), &next).is_err());
}

#[cfg(windows)]
#[test]
fn nobody_writes_renames_or_deletes_a_held_seed() {
    let official = trusted_bridge(1, 64);
    let raw = user_data(&windows_bootstrap::script(instance(), 1000, 1000));
    let (directory, path) = bridge_fixture(&raw, &official);
    let held = hold(&path, instance(), &official).unwrap();
    assert!(OpenOptions::new().write(true).open(&path).is_err());
    assert!(std::fs::rename(&path, directory.path().join("moved.img")).is_err());
    assert!(std::fs::remove_file(&path).is_err());
    // Readers, as QEMU is, still open it.
    File::open(&path).unwrap();
    drop(held);
    std::fs::rename(&path, directory.path().join("moved.img")).unwrap();
}

#[test]
fn a_copy_takes_the_new_account_id_and_keeps_every_other_byte() {
    let source = instance();
    let target = Uuid::from_u128(7);
    let script = windows_bootstrap::script(source, 1000, 1000);
    let raw = user_data(&script);
    let (directory, path) = fixture(&raw);
    let before = contents(&path);

    rebind_copy(&path, source, target).unwrap();
    assert_eq!(volume_id(&path), 0x1234_5678);

    let after = contents(&path);
    let updated = &after["user-data"];
    let expected = String::from_utf8(raw)
        .unwrap()
        .replace(&source.to_string(), &target.to_string());
    assert_eq!(updated.as_slice(), expected.as_bytes());
    assert!(!expected.contains(&source.to_string()));
    assert!(expected.contains("PRIVATE_FIXTURE"));
    for (name, bytes) in &before {
        if name != "user-data" {
            assert_eq!(&after[name], bytes, "{name} changed");
        }
    }
    assert_eq!(fs_len(&path), SEED_BYTES);
    assert_no_partial(directory.path());
    assert!(!migrate_bootstrap(&path, target).unwrap());
    assert!(migrate_bootstrap(&path, source).is_err());
}

#[test]
fn a_copy_of_a_copy_can_be_rebound_again() {
    let (first, second) = (Uuid::from_u128(7), Uuid::from_u128(8));
    let (_directory, path) = fixture(&user_data(&windows_bootstrap::script(
        instance(),
        1000,
        1000,
    )));
    rebind_copy(&path, instance(), first).unwrap();
    rebind_copy(&path, first, second).unwrap();
    assert!(!migrate_bootstrap(&path, second).unwrap());
}

#[test]
fn a_legacy_copy_still_upgrades_when_it_starts() {
    let target = Uuid::from_u128(7);
    let (_directory, path) = fixture(&user_data(windows_bootstrap::LEGACY_SCRIPT));
    rebind_copy(&path, instance(), target).unwrap();
    assert!(migrate_bootstrap(&path, target).unwrap());
    assert!(!migrate_bootstrap(&path, target).unwrap());
}

#[test]
fn a_seed_from_another_account_or_an_unchanged_id_is_refused_untouched() {
    let script = windows_bootstrap::script(instance(), 1000, 1000);
    let (directory, path) = fixture(&user_data(&script));
    let hash = digest(&path);
    for (source, target) in [
        (Uuid::from_u128(1), Uuid::from_u128(7)),
        (instance(), instance()),
        (instance(), Uuid::nil()),
    ] {
        assert!(rebind_copy(&path, source, target).is_err());
        assert_eq!(hash, digest(&path));
        assert_no_partial(directory.path());
    }
}

fn fs_len(path: &Path) -> u64 {
    std::fs::metadata(path).unwrap().len()
}

/// Read only: checks the real seed `CM_REAL_SEED` names, of account `CM_REAL_SEED_INSTANCE`
/// whose `meta-data` names `CM_REAL_SEED_IDENTITY`, the way a start does before it boots
/// (without the bridge, which needs the release's). For a test PC's existing accounts.
#[test]
#[ignore = "reads a real account's seed named in the environment"]
fn a_real_seed_passes_the_checks_a_start_makes() {
    let variable = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} is not set"));
    let path = PathBuf::from(variable("CM_REAL_SEED"));
    let instance = Uuid::parse_str(&variable("CM_REAL_SEED_INSTANCE")).unwrap();
    let identity = Uuid::parse_str(&variable("CM_REAL_SEED_IDENTITY")).unwrap();
    let mut seed = open_seed(&path, Sharing::Replaceable).unwrap();
    fat::check(&mut seed).unwrap();
    let raw = read_user_data(&mut seed).unwrap();
    let due = update_user_data(&raw, instance).unwrap().is_some();
    let mut found = cloud::findings(&mut seed, Some(identity)).unwrap();
    found.extend(cloud::user_data_findings(
        raw.strip_prefix(b"#cloud-config\n").unwrap(),
    ));
    eprintln!("checked; bootstrap update due: {due}; cloud-init differences: {found:?}");
    assert!(found.is_empty(), "{found:?}");
}
