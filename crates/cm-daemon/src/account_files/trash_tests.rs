use std::fs;

use cm_instance::testing::{disk_location, write_location_marker};
use pretty_assertions::assert_eq;

use super::*;

fn place() -> (tempfile::TempDir, DiskLocation) {
    let dir = tempfile::tempdir().unwrap();
    let parent = fs::canonicalize(dir.path()).unwrap();
    let place = disk_location(&parent);
    (dir, place)
}

/// An account's folder in `place`.
fn folder(place: &DiskLocation, name: &str) -> PathBuf {
    let folder = place.root.join(name);
    cm_platform::create_private_dir(&folder).unwrap();
    fs::write(folder.join("disk.img"), name).unwrap();
    folder
}

fn ours(_: &Path) -> io::Result<bool> {
    Ok(true)
}

/// Everything Claude Manager put into the trash of `place`.
fn listed(place: &DiskLocation) -> Option<Vec<(InstanceId, PathBuf)>> {
    list(place, Timestamp::now())
}

fn moved(taken: Taken) -> Moved {
    match taken {
        Taken::Moved(moved) => moved,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_folder_goes_into_the_trash_of_its_own_place() {
    let (_dir, place) = place();
    let account = InstanceId::generate();
    let own = folder(&place, &account.to_string());
    let other = folder(&place, &InstanceId::generate().to_string());

    let trashed = name(account, Timestamp::UNIX_EPOCH);
    let moved = moved(take(&place, &account.to_string(), &trashed, ours).unwrap());

    assert_eq!(moved.from, own);
    assert_eq!(moved.to, place.root.join(".trash").join(&trashed));
    assert!(!own.exists());
    assert_eq!(
        fs::read(moved.to.join("disk.img")).unwrap(),
        account.to_string().as_bytes()
    );
    assert!(other.join("disk.img").is_file());
    assert_eq!(listed(&place).unwrap(), [(account, moved.to)]);
    assert_eq!(
        take(&place, &account.to_string(), "again", ours).unwrap(),
        Taken::Nothing
    );
}

#[test]
fn nothing_is_taken_unless_it_is_what_was_meant() {
    let (_dir, place) = place();
    let own = folder(&place, "account");
    assert_eq!(
        take(&place, "account", "trashed", |found| {
            assert_eq!(found, own);
            Ok(false)
        })
        .unwrap(),
        Taken::NotOurs
    );
    assert!(own.join("disk.img").is_file());
    assert!(!place.root.join(".trash").exists());

    fs::write(place.root.join("file"), "").unwrap();
    assert!(take(&place, "file", "trashed", ours).is_err());
    assert!(place.root.join("file").is_file());
}

#[test]
fn nothing_is_taken_from_another_place() {
    let (_dir, place) = place();
    let own = folder(&place, "account");
    let marker = fs::read_to_string(place.root.join("location.json")).unwrap();
    let other = marker.replace(&place.id.to_string(), &uuid::Uuid::new_v4().to_string());
    assert_ne!(marker, other);
    write_location_marker(&place.root, &other);

    let taken = take(&place, "account", "trashed", |_| {
        panic!("not even looked at")
    });
    assert_eq!(taken.unwrap(), Taken::Away);
    assert!(own.join("disk.img").is_file());

    write_location_marker(&place.root, &marker);
    moved(take(&place, "account", "trashed", ours).unwrap());
}

#[test]
fn a_disk_that_went_away_does_not_count_as_empty() {
    let (_dir, place) = place();
    folder(&place, "account");
    let away = place.root.with_file_name("away");
    let taken = take(&place, "account", "trashed", |_| {
        fs::rename(&place.root, &away)?;
        Err(io::ErrorKind::NotFound.into())
    });
    assert_eq!(taken.unwrap(), Taken::Away);
    assert_eq!(listed(&place), None);
    assert!(!place.root.exists(), "nothing is made in its place");
    assert!(away.join("account/disk.img").is_file());
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    let (dir, place) = place();
    let precious = dir.path().join("precious");
    fs::create_dir(&precious).unwrap();
    std::os::unix::fs::symlink(&precious, place.root.join("account")).unwrap();
    assert!(take(&place, "account", "trashed", ours).is_err());
    std::os::unix::fs::symlink(&precious, place.root.join(TRASH)).unwrap();
    folder(&place, "other");
    assert!(take(&place, "other", "trashed", ours).is_err());
    assert_eq!(fs::read_dir(&precious).unwrap().count(), 0);
    assert!(place.root.join("other/disk.img").is_file());

    let account = InstanceId::generate();
    let trashed = name(account, Timestamp::UNIX_EPOCH);
    let theirs = precious.join(&trashed);
    fs::create_dir(&theirs).unwrap();
    let erased = erase_written(&place, account, &written(&trashed));
    assert_eq!(erased, Erased::Remains);
    assert!(theirs.is_dir());
    assert!(listed(&place).unwrap().is_empty());
}

#[test]
fn only_accounts_folders_count_as_trash() {
    let (_dir, place) = place();
    assert!(listed(&place).unwrap().is_empty());
    let account = InstanceId::generate();
    let trash = made(&place).unwrap();
    for other in [
        "notes".to_owned(),
        format!("{account}"),
        format!("{account}-"),
        format!("{account}-soon"),
        format!("{}-12", account.to_string().to_uppercase()),
        "-12".to_owned(),
    ] {
        fs::create_dir(trash.join(other)).unwrap();
    }
    fs::write(trash.join(format!("{account}-13")), "a file").unwrap();
    let at = Timestamp::from_millisecond(14).unwrap();
    let trashed = trash.join(name(account, at));
    fs::create_dir(&trashed).unwrap();
    assert_eq!(listed(&place).unwrap(), [(account, trashed)]);
    assert!(list(&place, at).unwrap().is_empty(), "put there since");
}

#[test]
fn only_what_is_written_down_is_erased() {
    let (_dir, place) = place();
    let account = InstanceId::generate();
    let trashed = name(account, Timestamp::UNIX_EPOCH);
    folder(&place, &account.to_string());
    let moved = moved(take(&place, &account.to_string(), &trashed, ours).unwrap());
    let other = folder(&place, "other");

    for (of, written_down) in [
        (InstanceId::generate(), written(&trashed)),
        (account, trashed.clone()),
        (account, written("../other")),
        (account, "other".to_owned()),
        (account, account.to_string()),
    ] {
        let erased = erase_written(&place, of, &written_down);
        assert_eq!(erased, Erased::Remains, "{written_down}");
    }
    assert!(other.join("disk.img").is_file());
    assert!(moved.to.join("disk.img").is_file());

    let written_down = written(&trashed);
    assert!(is_trashed(&written_down) && !is_trashed(&account.to_string()));
    let away = place.root.with_file_name("away");
    fs::rename(&place.root, &away).unwrap();
    assert_eq!(erase_written(&place, account, &written_down), Erased::Away);
    fs::rename(&away, &place.root).unwrap();
    for _ in 0..2 {
        assert_eq!(erase_written(&place, account, &written_down), Erased::Gone);
        assert!(!moved.to.exists());
    }
}

#[test]
fn a_disk_comes_back_only_where_none_is_and_if_it_is_needed() {
    let (_dir, place) = place();
    let account = InstanceId::generate();
    let own = folder(&place, &account.to_string());
    let take = || moved(take(&place, &account.to_string(), "trashed", ours).unwrap());
    let trashed = take().to;
    let restored = |is_needed| {
        let needs = |found: &Path| {
            assert_eq!(found, trashed);
            Ok(is_needed)
        };
        restore(&place, account, &trashed, needs).unwrap()
    };
    assert_eq!(restored(true), Restored::Back);
    assert!(own.join("disk.img").is_file());

    take();
    assert!(!is_marked(&trashed).unwrap());
    fs::write(trashed.join(MOVE_MARKER), "{}").unwrap();
    assert!(is_marked(&trashed).unwrap());
    assert_eq!(restored(false), Restored::Unclear);
    folder(&place, &account.to_string());
    assert_eq!(restored(true), Restored::HasOne);
    assert!(trashed.join("disk.img").is_file());
}

#[test]
fn a_place_goes_only_when_nothing_is_left_in_it() {
    let (_dir, place) = place();
    let account = folder(&place, "account");
    made(&place).unwrap();
    remove_empty_place(&place);
    assert!(account.join("disk.img").is_file());
    assert!(place.check().is_ok());

    fs::remove_dir_all(&account).unwrap();
    let trashed = made(&place).unwrap().join("someone's");
    fs::create_dir(&trashed).unwrap();
    remove_empty_place(&place);
    assert!(trashed.is_dir());
    assert!(place.check().is_ok());

    fs::remove_dir(&trashed).unwrap();
    fs::write(place.root.join(".DS_Store"), "").unwrap();
    remove_empty_place(&place);
    assert!(!place.root.exists());
    assert!(place.root.parent().unwrap().is_dir());
}
