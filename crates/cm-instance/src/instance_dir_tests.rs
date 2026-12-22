use cm_model::Profile;

use super::*;
use crate::testing::disk_location;

/// An account of its own whose disk belongs in a location beside the data folder.
fn in_a_location() -> (tempfile::TempDir, DiskLocation, InstanceDir) {
    let scratch = tempfile::tempdir().unwrap();
    let location = disk_location(scratch.path());
    let dir = InstanceDir::new(&scratch.path().join("instances"), Uuid::new_v4())
        .at(Some(location.clone()));
    (scratch, location, dir)
}

fn refusal(dir: &InstanceDir) -> io::Error {
    match dir.check_location() {
        Err(InstanceError::DiskLocationMissing { source, .. }) => source,
        other => panic!("expected the disk to be missing: {other:?}"),
    }
}

#[test]
fn layout_is_per_account() {
    let dir = InstanceDir::new(Path::new("/data/instances"), Uuid::nil());
    let root = Path::new("/data/instances/00000000-0000-0000-0000-000000000000");
    assert_eq!(dir.root(), root);
    assert_eq!(dir.location(), None);
    assert_eq!(dir.record(), root.join("instance.json"));
    assert_eq!(dir.keys(), root.join("keys"));
    assert_eq!(dir.creating_marker(), root.join(".creating"));
    assert_eq!(dir.vm(), root.join("vm"));
    assert_eq!(dir.disk(), root.join("vm/disk.img"));
    assert_eq!(dir.seed(), root.join("vm/seed.img"));
    assert_eq!(dir.uefi_variables(), root.join("vm/uefi-vars.fd"));
}

#[test]
fn a_location_takes_the_place_of_the_vm_folder_only() {
    let id = Uuid::from_u128(7);
    let location = DiskLocation {
        id: Uuid::from_u128(1),
        root: "/disk/Claude Manager Linux".into(),
        profile: Profile::Dev,
    };
    let in_data = InstanceDir::new(Path::new("/data/instances"), id);
    let dir = in_data.clone().at(Some(location.clone()));
    assert_eq!(dir.location(), Some(&location));
    let vm = location.root.join(id.to_string());
    assert_eq!(dir.vm(), vm);
    assert_eq!(dir.disk(), vm.join("disk.img"));
    assert_eq!(dir.seed(), vm.join("seed.img"));
    assert_eq!(dir.uefi_variables(), vm.join("uefi-vars.fd"));
    assert_eq!(dir.root(), in_data.root());
    assert_eq!(dir.record(), in_data.record());
    assert_eq!(dir.keys(), in_data.keys());
    assert_eq!(dir.creating_marker(), in_data.creating_marker());
    let back = dir.at(None);
    assert_eq!(back.location(), None);
    assert_eq!(back.vm(), in_data.vm());
}

#[test]
fn an_account_in_the_data_folder_has_nothing_to_check() {
    let dir = InstanceDir::new(Path::new("/nowhere/instances"), Uuid::nil());
    dir.check_location().unwrap();
}

#[test]
fn a_created_account_needs_its_disk_and_seed_in_the_location() {
    let (_scratch, location, dir) = in_a_location();
    dir.create_private_dirs().unwrap();
    // `create` has yet to write them.
    dir.check_location().unwrap();
    std::fs::write(dir.record(), b"{}").unwrap();
    for file in [dir.disk(), dir.seed()] {
        let error = refusal(&dir);
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
        assert!(
            error.to_string().starts_with(file.to_str().unwrap()),
            "{error}"
        );
        std::fs::create_dir(&file).unwrap();
        assert_eq!(refusal(&dir).kind(), io::ErrorKind::InvalidData);
        std::fs::remove_dir(&file).unwrap();
        std::fs::write(&file, b"data").unwrap();
    }
    dir.check_location().unwrap();
    std::fs::remove_dir_all(&location.root).unwrap();
    assert_eq!(refusal(&dir).kind(), io::ErrorKind::NotFound);
}

#[cfg(unix)]
#[test]
fn a_link_does_not_stand_in_for_the_disk() {
    let (scratch, _location, dir) = in_a_location();
    dir.create_private_dirs().unwrap();
    for file in [dir.record(), dir.disk(), dir.seed()] {
        std::fs::write(&file, b"data").unwrap();
    }
    dir.check_location().unwrap();
    let elsewhere = scratch.path().join("disk.img");
    std::fs::rename(dir.disk(), &elsewhere).unwrap();
    std::os::unix::fs::symlink(&elsewhere, dir.disk()).unwrap();
    assert_eq!(refusal(&dir).kind(), io::ErrorKind::InvalidData);
}

#[test]
fn only_the_accounts_folder_is_made_in_a_location() {
    let (scratch, location, dir) = in_a_location();
    dir.create_private_dirs().unwrap();
    assert!(dir.root().is_dir());
    assert!(!dir.root().join("vm").exists());
    cm_platform::check_private_directory(&dir.vm()).unwrap();
    // Somebody's folder with this name is not taken over.
    assert!(dir.create_private_dirs().is_err());

    std::fs::rename(&location.root, scratch.path().join("away")).unwrap();
    assert!(dir.create_private_dirs().is_err());
    assert!(!location.root.exists());
}

#[test]
fn a_folder_is_this_computers_only_with_its_record() {
    let (_scratch, _location, dir) = in_a_location();
    assert!(!dir.is_made_here().unwrap());
    dir.create_private_dirs().unwrap();
    assert!(!dir.is_made_here().unwrap());
    // Its disk was going to the data folder, or to another location.
    for elsewhere in [String::new(), Uuid::new_v4().to_string()] {
        std::fs::write(dir.creating_marker(), elsewhere).unwrap();
        assert!(!dir.is_made_here().unwrap());
    }
    std::fs::write(dir.creating_marker(), dir.creating_marker_text()).unwrap();
    assert!(dir.is_made_here().unwrap());
    std::fs::remove_file(dir.creating_marker()).unwrap();
    std::fs::write(dir.record(), b"").unwrap();
    assert!(dir.is_made_here().unwrap());
}

#[test]
fn half_a_linux_is_ours_only_where_it_was_being_made() {
    let scratch = tempfile::tempdir().unwrap();
    let [here, there] = ["here", "there"].map(|name| {
        let parent = scratch.path().join(name);
        std::fs::create_dir(&parent).unwrap();
        disk_location(&parent)
    });
    let data = InstanceDir::new(&scratch.path().join("instances"), Uuid::new_v4());
    let (here, there) = (data.clone().at(Some(here)), data.clone().at(Some(there)));
    assert!(!here.is_half_made().unwrap());

    here.create_private_dirs().unwrap();
    std::fs::write(here.creating_marker(), here.creating_marker_text()).unwrap();
    assert!(here.is_half_made().unwrap());
    assert!(!there.is_half_made().unwrap());
    assert!(!data.is_half_made().unwrap());

    // As every version before locations left it.
    std::fs::write(data.creating_marker(), b"").unwrap();
    assert!(data.is_half_made().unwrap());
    assert!(!here.is_half_made().unwrap());
    std::fs::write(data.record(), b"{}").unwrap();
    assert!(!data.is_half_made().unwrap());
}
