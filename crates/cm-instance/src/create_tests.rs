use std::path::PathBuf;

use super::*;
use crate::testing::{disk_location, write_location_marker};

const DISK_BYTES: u64 = 4 << 20;

struct Fixture {
    scratch: tempfile::TempDir,
    base: PathBuf,
    dir: InstanceDir,
}

impl Fixture {
    fn new() -> Self {
        let scratch = tempfile::tempdir().unwrap();
        let base = scratch.path().join("base.raw");
        disk::create_sparse_disk(&base, 1 << 20).unwrap();
        let dir = InstanceDir::new(&scratch.path().join("instances"), Uuid::new_v4());
        Self { scratch, base, dir }
    }

    fn in_a_location() -> Self {
        let mut fixture = Self::new();
        let location = disk_location(fixture.scratch.path());
        fixture.dir = fixture.dir.at(Some(location));
        fixture
    }

    fn location_root(&self) -> PathBuf {
        self.dir.location().unwrap().root.clone()
    }

    fn write(&self) -> Result<()> {
        let files = NewFiles {
            id: Uuid::new_v4(),
            hostname: "test-laptop".into(),
            timezone: "UTC".into(),
            disk_bytes: DISK_BYTES,
            user: GuestUser::from_host("tester", 501, 20, Path::new("/Users/me")).unwrap(),
            network_mac: "aa:bb:cc:00:00:01".into(),
        };
        write_files(&self.dir, &self.base, &files, None)
    }

    /// What a `create` that was cut short leaves behind.
    fn leave_unfinished(&self) {
        self.dir.create_private_dirs().unwrap();
        std::fs::write(self.dir.creating_marker(), self.dir.creating_marker_text()).unwrap();
        cm_guest::keys::create_instance_keys(&self.dir.keys()).unwrap();
        std::fs::write(self.dir.disk(), b"half a disk").unwrap();
    }

    fn assert_written(&self) {
        assert_eq!(
            std::fs::metadata(self.dir.disk()).unwrap().len(),
            DISK_BYTES
        );
        assert!(self.dir.seed().is_file());
        assert!(self.dir.keys().is_dir());
    }
}

#[test]
fn an_unfinished_account_in_the_data_folder_is_discarded_at_once() {
    let fixture = Fixture::new();
    fixture.leave_unfinished();
    remove_partial(&fixture.dir);
    assert_eq!(std::fs::read_dir(fixture.dir.root()).unwrap().count(), 0);
    fixture.write().unwrap();
    fixture.assert_written();
}

#[test]
fn an_unfinished_account_is_discarded_once_the_disks_folder_is_back() {
    let fixture = Fixture::in_a_location();
    fixture.leave_unfinished();
    let root = fixture.location_root();
    let away = fixture.scratch.path().join("away");
    std::fs::rename(&root, &away).unwrap();

    remove_partial(&fixture.dir);
    assert!(!fixture.dir.keys().exists());
    assert!(fixture.dir.creating_marker().exists());
    assert!(matches!(
        fixture.write(),
        Err(InstanceError::DiskLocationMissing { .. })
    ));
    assert!(fixture.dir.creating_marker().exists());
    assert!(!root.exists());

    std::fs::rename(&away, &root).unwrap();
    fixture.write().unwrap();
    fixture.assert_written();
}

#[cfg(unix)]
#[test]
fn what_cannot_be_removed_from_a_location_is_tried_again() {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::in_a_location();
    fixture.leave_unfinished();
    let stuck = fixture.dir.vm().join("stuck");
    std::fs::create_dir(&stuck).unwrap();
    std::fs::write(stuck.join("file"), b"").unwrap();
    std::fs::set_permissions(&stuck, Permissions::from_mode(0o500)).unwrap();
    assert!(matches!(fixture.write(), Err(InstanceError::Io { .. })));
    assert!(fixture.dir.creating_marker().exists());

    std::fs::set_permissions(&stuck, Permissions::from_mode(0o700)).unwrap();
    fixture.write().unwrap();
    fixture.assert_written();
}

#[test]
fn another_folder_in_the_locations_place_is_left_alone() {
    let fixture = Fixture::in_a_location();
    fixture.leave_unfinished();
    let other = serde_json::json!({"format": 1, "id": Uuid::new_v4(), "profile": "dev"});
    write_location_marker(&fixture.location_root(), &other.to_string());
    remove_partial(&fixture.dir);
    assert_eq!(std::fs::read(fixture.dir.disk()).unwrap(), b"half a disk");
    assert!(fixture.dir.creating_marker().exists());
}

#[test]
fn empty_folders_from_before_the_marker_are_no_unknown_files() {
    for fixture in [Fixture::new(), Fixture::in_a_location()] {
        fixture.dir.create_private_dirs().unwrap();
        fixture.write().unwrap();
        fixture.assert_written();
    }
}

/// Another computer that has an account with the same id may have made its disk there since.
#[cfg(unix)]
#[test]
fn what_was_removed_from_a_location_is_not_removed_again() {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::in_a_location();
    fixture.leave_unfinished();
    let set_mode = |mode| {
        std::fs::set_permissions(fixture.dir.root(), Permissions::from_mode(mode)).unwrap();
    };
    // The marker cannot go with the disk.
    set_mode(0o500);
    remove_partial(&fixture.dir);
    set_mode(0o700);
    assert!(!fixture.dir.vm().exists());
    assert!(fixture.dir.creating_marker().exists());

    std::fs::create_dir(fixture.dir.vm()).unwrap();
    std::fs::write(fixture.dir.disk(), b"another computer's").unwrap();
    for _ in 0..2 {
        fixture.write().unwrap_err();
        let kept = std::fs::read(fixture.dir.disk()).unwrap();
        assert_eq!(kept, b"another computer's");
    }
}

#[test]
fn a_disk_with_the_accounts_id_that_this_create_did_not_make_stays() {
    let mut fixture = Fixture::in_a_location();
    let first = fixture.location_root();
    fixture.leave_unfinished();
    // The account belongs in another location by now, where another computer has one with its id.
    let other = fixture.scratch.path().join("other");
    std::fs::create_dir(&other).unwrap();
    let id = fixture.dir.vm().file_name().unwrap().to_owned();
    fixture.dir = fixture.dir.clone().at(Some(disk_location(&other)));
    std::fs::create_dir(fixture.dir.vm()).unwrap();
    std::fs::write(fixture.dir.disk(), b"another account's").unwrap();

    assert!(matches!(fixture.write(), Err(InstanceError::Io { .. })));
    assert_eq!(
        std::fs::read(fixture.dir.disk()).unwrap(),
        b"another account's"
    );
    assert!(first.join(id).join("disk.img").exists());
}

#[cfg(unix)]
#[test]
fn files_that_cannot_be_looked_for_are_not_taken_for_missing() {
    use std::fs::Permissions;
    use std::os::unix::fs::PermissionsExt;

    let fixture = Fixture::new();
    fixture.write().unwrap();
    let made = std::fs::read(fixture.dir.disk()).unwrap();
    let set_mode = |mode| {
        std::fs::set_permissions(fixture.dir.root(), Permissions::from_mode(mode)).unwrap();
    };
    set_mode(0o000);
    let refused = fixture.write();
    set_mode(0o700);
    assert!(
        matches!(refused, Err(InstanceError::Io { .. })),
        "{refused:?}"
    );
    assert_eq!(std::fs::read(fixture.dir.disk()).unwrap(), made);
}

#[test]
fn a_failed_create_leaves_only_the_location_itself() {
    let fixture = Fixture::in_a_location();
    std::fs::remove_file(&fixture.base).unwrap();
    assert!(matches!(fixture.write(), Err(InstanceError::Disk(_))));
    assert_eq!(std::fs::read_dir(fixture.dir.root()).unwrap().count(), 0);
    let left: Vec<_> = std::fs::read_dir(fixture.location_root())
        .unwrap()
        .map(|entry| entry.unwrap().file_name())
        .collect();
    assert_eq!(left, ["location.json"]);
}
