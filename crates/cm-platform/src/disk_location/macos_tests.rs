//! The Mac's own rules.
//!
//! One test opens every disk connected to this Mac, changing nothing. macOS may ask the person
//! about that, so it is left out unless asked for:
//! `cargo test -p cm-platform every_disk_here -- --ignored --nocapture`.
#![allow(clippy::unwrap_used)]

use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

use super::tests::{chosen, disk, rules};
use super::*;
use crate::{MountedVolume, std_child_output};

const ROOMY: u64 = 1 << 40;

fn refused(folder: &Path) -> DiskFolderRefusal {
    inspect(folder, &rules(), &disk(ROOMY)).err().unwrap()
}

/// What is said of `folder` when its disk is like `change` makes it.
fn refused_on(folder: &Path, change: impl Fn(&mut MountedVolume)) -> DiskFolderRefusal {
    let volume = |opened: &fs::File| {
        let mut volume = disk(ROOMY)(opened)?;
        volume.mount_point = PathBuf::from("/Volumes/Work");
        change(&mut volume);
        Ok(volume)
    };
    inspect(folder, &rules(), &volume).err().unwrap()
}

fn set_mode(path: &Path, mode: u32) {
    fs::set_permissions(path, Permissions::from_mode(mode)).unwrap();
}

/// What `ls` says of `path` itself, a line for each entry of its access list after the first.
fn listed(path: &Path) -> Vec<String> {
    let output = std_child_output(Command::new("/bin/ls").arg("-lde").arg(path)).unwrap();
    assert!(output.status.success());
    let text = String::from_utf8(output.stdout).unwrap();
    text.lines().map(str::to_owned).collect()
}

#[test]
fn a_folder_locked_in_the_finder_cannot_be_written_to() {
    let (_dir, folder) = chosen();
    let set = |flag: &str| {
        let mut command = Command::new("/usr/bin/chflags");
        let output = std_child_output(command.arg(flag).arg(&folder)).unwrap();
        assert!(output.status.success());
    };
    set("uchg");
    let refused = refused(&folder);
    set("nouchg");
    assert_eq!(refused.code(), "not_writable");
    assert_eq!(refused.path(), folder);
}

#[test]
fn only_apfs_on_this_computers_own_disks_will_do() {
    let (_dir, folder) = chosen();
    let refused = |change: fn(&mut MountedVolume)| {
        let refused = refused_on(&folder, change);
        assert_eq!(refused.path(), Path::new("/Volumes/Work"), "{refused:?}");
        refused
    };
    for (kernel_name, name) in [
        ("exfat", "exFAT"),
        ("msdos", "FAT"),
        ("hfs", "HFS+"),
        ("ntfs", "NTFS"),
        ("ufsd_NTFS", "NTFS"),
        ("zfs", "zfs"),
    ] {
        let refused = refused_on(&folder, |volume| {
            volume.file_system = kernel_name.to_owned();
        });
        let DiskFolderRefusal::FileSystem { path, file_system } = refused else {
            panic!("{refused:?}");
        };
        assert_eq!(path, Path::new("/Volumes/Work"));
        assert_eq!(file_system, name);
    }
    // On a network, how the other computer's disk is formatted doesn't matter.
    let network = |volume: &mut MountedVolume| {
        volume.is_local = false;
        volume.file_system = "smbfs".to_owned();
    };
    assert_eq!(refused(network).code(), "network");
    let read_only = |volume: &mut MountedVolume| volume.is_read_only = true;
    assert_eq!(refused(read_only).code(), "read_only");
}

/// Shows what they answer, too.
#[test]
#[ignore = "opens every disk connected to this Mac"]
fn every_disk_here_is_accepted_or_refused_for_a_reason() {
    for volume in crate::mounted_volumes().unwrap() {
        if !volume.mount_point.starts_with("/Volumes") {
            continue;
        }
        let checked = check_disk_folder(&volume.mount_point, &rules())
            .map(|folder| {
                let DiskFolder {
                    is_external,
                    is_encrypted,
                    has_other_users,
                    ..
                } = folder;
                (is_external, is_encrypted, has_other_users)
            })
            .map_err(|refused| refused.code());
        println!("{volume:?}: external, encrypted, open to others {checked:?}");
        let may_do = volume.is_local && !volume.is_read_only && volume.file_system == "apfs";
        assert!(
            may_do || checked.is_err(),
            "{}",
            volume.mount_point.display()
        );
    }
}

#[test]
fn the_sealed_startup_volume_cant_be_written_rather_than_being_a_read_only_disk() {
    let refused = check_disk_folder(Path::new("/"), &rules()).unwrap_err();
    assert_eq!(refused.code(), "not_writable");
    assert_eq!(refused.path(), Path::new("/"));
}

#[test]
fn however_a_folder_is_spelled_it_has_one_location() {
    let (_dir, folder) = chosen();
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    let text = folder.to_str().unwrap();
    let mut spellings = vec![
        format!("{text}/"),
        format!("{text}/."),
        format!("{text}/../disk"),
        text.replace('/', "//"),
    ];
    // Neither is there when the tests' folder is on a disk of another kind.
    let others = [
        format!("/System/Volumes/Data{text}"),
        text.replace("/disk", "/DISK"),
    ];
    spellings.extend(others.into_iter().filter(|path| Path::new(path).exists()));
    for spelling in spellings {
        let found = prepare(Path::new(&spelling), &rules(), &disk(ROOMY)).unwrap();
        let expected = PreparedDiskLocation {
            is_new: false,
            ..made.clone()
        };
        assert_eq!(found, expected, "{spelling}");
    }
}

#[test]
fn a_link_is_named_wherever_it_is() {
    let (dir, folder) = chosen();
    let inside = folder.join("inside");
    fs::create_dir(&inside).unwrap();
    let dir = fs::canonicalize(dir.path()).unwrap();
    let link = dir.join("link");
    symlink(&folder, &link).unwrap();
    for path in [&link, &link.join("inside")] {
        let refused = refused(path);
        assert_eq!(refused.code(), "link");
        assert_eq!(refused.path(), link);
    }
    // In the location's place, even one that leads to a location.
    let made = prepare(&inside, &rules(), &disk(ROOMY)).unwrap();
    let place = folder.join("Claude Manager Linux");
    symlink(&made.root, &place).unwrap();
    let refused = refused(&folder);
    assert_eq!(refused.code(), "link");
    assert_eq!(refused.path(), place);
    assert_eq!(read_disk_location(&made.root).unwrap().id, made.id);
    for through in [place, link.join("inside/Claude Manager Linux")] {
        let error = read_disk_location(&through).unwrap_err();
        assert_eq!(error.raw_os_error(), Some(libc::ELOOP), "{error}");
    }
}

#[test]
fn a_link_in_place_of_the_marker_is_no_marker() {
    let (_dir, folder) = chosen();
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    let marker = made.root.join("location.json");
    let elsewhere = folder.join("elsewhere.json");
    fs::rename(&marker, &elsewhere).unwrap();
    symlink(&elsewhere, &marker).unwrap();
    let refused = refused(&folder);
    assert_eq!(refused.code(), "taken");
    assert_eq!(refused.path(), made.root);
}

#[test]
fn a_disk_by_the_locations_name_is_a_disk() {
    let (_dir, folder) = chosen();
    let disk_root = folder.join("Claude Manager Linux");
    fs::create_dir(&disk_root).unwrap();
    let volume = |opened: &fs::File| {
        Ok(MountedVolume {
            mount_point: disk_root.clone(),
            ..disk(ROOMY)(opened)?
        })
    };
    let place = inspect(&disk_root, &rules(), &volume).unwrap();
    assert_eq!(place.root, disk_root.join("Claude Manager Linux"));
}

#[test]
fn where_synced_folders_are_is_refused_before_it_is_opened() {
    // Opening it would ask whoever runs the tests for permission.
    let home = crate::user_home_dir().unwrap();
    let path = home.join("Library/CloudStorage/Example/Disks");
    let refused = refused(&path);
    assert_eq!(refused.code(), "cloud");
    assert_eq!(refused.path(), path);
}

#[test]
fn an_access_list_the_folder_hands_down_does_not_reach_a_location() {
    let (_dir, folder) = chosen();
    let entry = "everyone allow list,search,readattr,read,write,add_file,file_inherit,\
                 directory_inherit";
    let output = std_child_output(Command::new("/bin/chmod").args(["+a", entry]).arg(&folder));
    assert!(output.unwrap().status.success());
    let plain = folder.join("plain");
    fs::create_dir(&plain).unwrap();
    assert_eq!(listed(&plain).len(), 2, "the folder hands nothing down");

    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    for path in [&made.root, &made.root.join("location.json")] {
        assert_eq!(listed(path).len(), 1, "{:?}", listed(path));
        assert_eq!(fs::metadata(path).unwrap().mode() & 0o077, 0);
    }
}

#[test]
fn a_location_opened_to_others_is_found_and_closed_again() {
    let (_dir, folder) = chosen();
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    let marker = made.root.join("location.json");
    for (path, mode) in [(&made.root, 0o755), (&marker, 0o644)] {
        set_mode(path, mode);
        let error = read_disk_location(&made.root).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::PermissionDenied);
        let found = inspect(&folder, &rules(), &disk(ROOMY)).unwrap().found;
        assert!(matches!(found, Found::Location(id) if id == made.id));
        let again = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
        assert_eq!((again.id, again.is_new), (made.id, false));
        assert_eq!(read_disk_location(&made.root).unwrap().id, made.id);
    }
}

#[test]
fn folders_this_person_may_not_use_are_told_apart() {
    let (_dir, folder) = chosen();
    let inside = folder.join("inside");
    fs::create_dir(&inside).unwrap();
    set_mode(&folder, 0o500);
    assert_eq!(refused(&folder).code(), "not_writable");
    assert_eq!(refused(&folder).path(), folder);
    set_mode(&folder, 0o000);
    let closed = [refused(&folder), refused(&inside)];
    // One that shows what is in it without letting anyone get there.
    set_mode(&folder, 0o600);
    let shut = refused(&folder);
    set_mode(&folder, 0o700);
    for (refused, path) in closed
        .iter()
        .zip([&folder, &inside])
        .chain([(&shut, &folder)])
    {
        assert_eq!(refused.code(), "no_permission");
        assert_eq!(refused.path(), path);
        assert!(refused.os_error().is_some());
    }
    // One that exists already needs no more folders made beside it.
    let made = prepare(&folder, &rules(), &disk(ROOMY)).unwrap();
    set_mode(&folder, 0o500);
    let again = prepare(&folder, &rules(), &disk(ROOMY));
    set_mode(&folder, 0o700);
    assert_eq!(again.unwrap().id, made.id);
}

#[test]
fn another_users_folder_in_the_locations_place_is_taken() {
    let system = system::open_folder(Path::new("/usr/share")).unwrap();
    let error = system::check_owner(&system).unwrap_err();
    assert!(matches!(
        refused_inside(Path::new("/Volumes/Work/Claude Manager Linux"), error),
        DiskFolderRefusal::Taken { .. }
    ));
}

#[test]
fn a_disk_that_is_not_connected_is_told_from_a_folder_that_is_gone() {
    let disk = PathBuf::from("/Volumes").join(Uuid::now_v7().to_string());
    for path in [disk.clone(), disk.join("folder")] {
        assert_eq!(refused(&path).code(), "disk_missing");
        assert_eq!(refused(&path).path(), path);
    }
}

#[test]
fn what_the_system_says_becomes_a_reason_of_its_own() {
    let path = Path::new("/Volumes/Work/folder");
    let code = |error| system::refused(path, io::Error::from_raw_os_error(error)).code();
    assert_eq!(code(libc::ENAMETOOLONG), "path_too_long");
    assert_eq!(code(libc::EROFS), "read_only");
    assert_eq!(code(libc::EACCES), "no_permission");
    assert_eq!(code(libc::EPERM), "refused");
    assert_eq!(code(libc::ENOTDIR), "not_a_folder");
    assert_eq!(code(libc::EIO), "unreadable");
}
