use serde_json::{Value, json};

use super::*;
use crate::testing::{disk_location, write_location_marker};

const MARKER: &str = "location.json";

fn marker(location: &DiskLocation) -> Value {
    json!({"format": 1, "id": location.id, "profile": "dev"})
}

/// Why the check fails, which is always reported as this location being away.
fn refusal(location: &DiskLocation) -> io::Error {
    match location.check() {
        Err(InstanceError::DiskLocationMissing { root, source }) => {
            assert_eq!(root, location.root);
            source
        }
        other => panic!("expected the location to be missing: {other:?}"),
    }
}

#[test]
fn accepts_the_folder_the_user_chose() {
    let scratch = tempfile::tempdir().unwrap();
    let location = disk_location(scratch.path());
    location.check().unwrap();
    // A newer version may have more to say in it.
    let mut newer = marker(&location);
    newer["label"] = json!("Work");
    write_location_marker(&location.root, &newer.to_string());
    location.check().unwrap();
}

#[test]
fn a_folder_that_is_away_or_empty_is_missing() {
    let scratch = tempfile::tempdir().unwrap();
    let location = disk_location(scratch.path());
    std::fs::remove_file(location.root.join(MARKER)).unwrap();
    assert_eq!(refusal(&location).kind(), io::ErrorKind::NotFound);
    std::fs::remove_dir(&location.root).unwrap();
    assert_eq!(refusal(&location).kind(), io::ErrorKind::NotFound);
    assert!(!location.root.exists());
}

#[test]
fn a_path_without_a_root_is_looked_up_nowhere() {
    for path in ["", "Claude Manager Linux"] {
        let location = DiskLocation {
            id: Uuid::new_v4(),
            root: path.into(),
            profile: Profile::Dev,
        };
        assert_eq!(refusal(&location).kind(), io::ErrorKind::InvalidFilename);
    }
}

#[test]
fn another_location_or_profile_in_its_place_does_not_count() {
    let scratch = tempfile::tempdir().unwrap();
    let location = disk_location(scratch.path());
    for (field, value) in [("id", json!(Uuid::new_v4())), ("profile", json!("prod"))] {
        let mut other = marker(&location);
        other[field] = value;
        write_location_marker(&location.root, &other.to_string());
        assert_eq!(
            refusal(&location).kind(),
            io::ErrorKind::InvalidData,
            "{field}"
        );
    }
}

#[test]
fn a_broken_unknown_or_oversized_marker_does_not_count() {
    let scratch = tempfile::tempdir().unwrap();
    let location = disk_location(scratch.path());
    let valid = marker(&location).to_string();
    let unknown = valid.replace("\"format\":1", "\"format\":2");
    assert_ne!(unknown, valid);
    let nameless = json!({"format": 1, "profile": "dev"}).to_string();
    let padded = valid.clone() + &" ".repeat(4096);
    for text in ["", "{", "[]", &unknown, &nameless, &padded] {
        write_location_marker(&location.root, text);
        assert_eq!(
            refusal(&location).kind(),
            io::ErrorKind::InvalidData,
            "{text:.60}"
        );
    }
    write_location_marker(&location.root, &valid);
    location.check().unwrap();
}

#[cfg(unix)]
#[test]
fn a_folder_or_marker_that_others_can_read_does_not_count() {
    use std::os::unix::fs::PermissionsExt;

    let scratch = tempfile::tempdir().unwrap();
    let location = disk_location(scratch.path());
    for (path, shared, private) in [
        (location.root.clone(), 0o750, 0o700),
        (location.root.join(MARKER), 0o640, 0o600),
    ] {
        let set_mode = |mode| {
            let permissions = std::fs::Permissions::from_mode(mode);
            std::fs::set_permissions(&path, permissions).unwrap();
        };
        set_mode(shared);
        assert_eq!(
            refusal(&location).kind(),
            io::ErrorKind::PermissionDenied,
            "{}",
            path.display()
        );
        set_mode(private);
        location.check().unwrap();
    }
}

#[cfg(unix)]
#[test]
fn links_are_not_followed() {
    use std::os::unix::fs::symlink;

    let scratch = tempfile::tempdir().unwrap();
    let location = disk_location(scratch.path());
    let elsewhere = scratch.path().join("elsewhere");
    for path in [location.root.clone(), location.root.join(MARKER)] {
        std::fs::rename(&path, &elsewhere).unwrap();
        symlink(&elsewhere, &path).unwrap();
        refusal(&location);
        std::fs::remove_file(&path).unwrap();
        std::fs::rename(&elsewhere, &path).unwrap();
        location.check().unwrap();
    }
}
