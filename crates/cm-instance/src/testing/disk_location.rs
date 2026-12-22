//! A folder for accounts' Linux disks as the app prepares it: private, with its `location.json`.

use std::path::Path;

use cm_model::Profile;
use uuid::Uuid;

use crate::DiskLocation;

/// Makes `<parent>/Claude Manager Linux`, by its canonical path as the app does: a location is
/// not found through links.
pub fn disk_location(parent: &Path) -> DiskLocation {
    let parent = cm_platform::without_verbatim_prefix(&parent.canonicalize().unwrap());
    let location = DiskLocation {
        id: Uuid::new_v4(),
        root: parent.join("Claude Manager Linux"),
        profile: Profile::Dev,
    };
    cm_platform::create_private_dir(&location.root).unwrap();
    let marker = serde_json::json!({
        "format": 1,
        "id": location.id,
        "profile": location.profile,
    });
    write_location_marker(&location.root, &marker.to_string());
    location
}

/// Replaces the `location.json` in `root`, for the user alone as the app writes it.
pub fn write_location_marker(root: &Path, text: &str) {
    let path = root.join("location.json");
    std::fs::write(&path, text).unwrap();
    let file = std::fs::File::open(&path).unwrap();
    cm_platform::protect_private_file(&path, &file).unwrap();
}
