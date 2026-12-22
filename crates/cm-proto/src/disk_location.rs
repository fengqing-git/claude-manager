//! Where accounts' Linux disks are: in Claude Manager's data folder, or in a folder it made on
//! another disk (`diskLocation.*`, `docs/data-model.md`). Moving one is in
//! [`crate::disk_move`].

use cm_model::{DiskLocationId, InstanceId};
use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::view::OsError;

/// Where accounts' disks go.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase", deny_unknown_fields)]
pub enum DiskTarget {
    /// Claude Manager's data folder.
    Default,
    /// A place known already (`DiskPlaceView::id`).
    Location { id: DiskLocationId },
    /// A folder the person chose: the disks go in the folder Claude Manager makes in it, and
    /// choosing that folder itself means the same.
    Folder { path: String },
}

/// Parameters of `diskLocation.check`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CheckDiskFolder {
    /// The folder the person chose.
    pub path: String,
}

/// Parameters of `diskLocation.setDefault`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetDefaultDiskLocation {
    pub to: DiskTarget,
}

/// Parameters of `diskLocation.relocate`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RelocateDisks {
    pub location: DiskLocationId,
    /// The folder that holds the place now, or the place itself.
    pub path: String,
}

/// Every place accounts' disks may be: the answer of every `diskLocation.*` method but
/// `diskLocation.check`, and the data of `diskLocation.changed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiskLocations {
    /// Claude Manager's data folder.
    pub default: DiskPlaceView,
    /// The folders on other disks, oldest first.
    pub locations: Vec<DiskPlaceView>,
    /// Where new accounts' disks go; absent for the data folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub new_accounts: Option<DiskLocationId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiskPlaceView {
    /// Absent for the data folder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub id: Option<DiskLocationId>,
    /// The folder that holds the disks.
    pub path: String,
    /// Free space on its disk, in bytes; absent while it can't be reached.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub available_bytes: Option<u64>,
    /// The accounts whose disks are there, in the person's order.
    pub accounts: Vec<DiskPlaceAccount>,
    /// Why it can't be reached; absent while it can.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub missing: Option<DiskMissing>,
}

/// An account's disk in a place. Both sizes are absent while the place can't be reached.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiskPlaceAccount {
    pub instance: InstanceId,
    /// What it takes there, counted as `system.diskUsage` does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub bytes: Option<u64>,
    /// What another disk must have free to take it: a whole copy, and some room for it to grow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub needed_bytes: Option<u64>,
}

/// Why a place, and so the disks in it, can't be reached. The daemon looks again every few
/// seconds, and clears this by itself once the place is back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiskMissing {
    /// Where the place was; its disk may have another path now.
    pub path: String,
    pub cause: DiskMissingCause,
    /// When the daemon first found it so.
    pub since: Timestamp,
    /// What the system said, for 「詳細資訊」.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub os_error: Option<OsError>,
}

/// In errors (`disk_missing`), `reason` has the same names in snake case.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DiskMissingCause {
    /// Its disk is not connected, or another disk is at its path.
    NotConnected,
    /// Its disk is there, but the folder is not, or is no longer this place.
    FolderMissing,
    /// macOS refused Claude Manager's background service whatever the permissions say
    /// (`EPERM`), as for shared folders.
    Refused,
    /// The folder's own permissions keep the user out.
    NoPermission,
    /// Reading it failed in another way (`osError`).
    Unreadable,
}

/// The answer of `diskLocation.check`: a folder accounts' disks can go in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiskFolderCheck {
    /// The place in it, made already or not.
    pub path: String,
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub available_bytes: u64,
    /// As people know it, such as `APFS`.
    pub file_system: String,
    /// On a disk that can be unplugged.
    pub is_external: bool,
    /// Absent when the system does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub is_encrypted: Option<bool>,
    /// Other people use this computer too, and folders' permissions may not keep them out of this
    /// disk while it is connected. Only present while true.
    #[serde(default, skip_serializing_if = "is_false")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub has_other_users: bool,
    /// The place known already that is there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub existing: Option<DiskLocationId>,
}

fn is_false(value: &bool) -> bool {
    !value
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    const LOCATION: &str = "0190b8a0-0000-7000-8000-0000000000d1";
    const ACCOUNT: &str = "0190b8a0-0000-7000-8000-000000000001";

    #[test]
    fn targets_are_tagged_objects() {
        let id: DiskLocationId = LOCATION.parse().unwrap();
        for (target, wire) in [
            (DiskTarget::Default, json!({"kind": "default"})),
            (
                DiskTarget::Location { id },
                json!({"kind": "location", "id": LOCATION}),
            ),
            (
                DiskTarget::Folder {
                    path: "/Volumes/T7".into(),
                },
                json!({"kind": "folder", "path": "/Volumes/T7"}),
            ),
        ] {
            assert_eq!(serde_json::to_value(&target).unwrap(), wire);
            assert_eq!(serde_json::from_value::<DiskTarget>(wire).unwrap(), target);
        }
        let extra = json!({"kind": "folder", "path": "/Volumes/T7", "id": LOCATION});
        assert!(serde_json::from_value::<DiskTarget>(extra).is_err());
    }

    #[test]
    fn a_place_says_nothing_of_what_is_not_known() {
        let place = DiskPlaceView {
            id: None,
            path: "/data".into(),
            available_bytes: Some(410 << 30),
            accounts: Vec::new(),
            missing: None,
        };
        assert_eq!(
            serde_json::to_value(&place).unwrap(),
            json!({"path": "/data", "availableBytes": 410_u64 << 30, "accounts": []})
        );
    }

    #[test]
    fn a_missing_place_says_why_and_since_when() {
        let locations = DiskLocations {
            default: DiskPlaceView {
                id: None,
                path: "/data".into(),
                available_bytes: Some(1),
                accounts: Vec::new(),
                missing: None,
            },
            locations: vec![DiskPlaceView {
                id: Some(LOCATION.parse().unwrap()),
                path: "/Volumes/T7/Claude Manager Linux".into(),
                available_bytes: None,
                accounts: vec![DiskPlaceAccount {
                    instance: ACCOUNT.parse().unwrap(),
                    bytes: None,
                    needed_bytes: None,
                }],
                missing: Some(DiskMissing {
                    path: "/Volumes/T7/Claude Manager Linux".into(),
                    cause: DiskMissingCause::NotConnected,
                    since: "2026-12-23T09:41:00Z".parse().unwrap(),
                    os_error: None,
                }),
            }],
            new_accounts: Some(LOCATION.parse().unwrap()),
        };
        let wire = serde_json::to_value(&locations).unwrap();
        assert_eq!(
            wire["locations"][0],
            json!({
                "id": LOCATION,
                "path": "/Volumes/T7/Claude Manager Linux",
                "accounts": [{"instance": ACCOUNT}],
                "missing": {
                    "path": "/Volumes/T7/Claude Manager Linux",
                    "cause": "notConnected",
                    "since": "2026-12-23T09:41:00Z",
                },
            })
        );
        assert_eq!(wire["newAccounts"], LOCATION);
        assert_eq!(
            serde_json::from_value::<DiskLocations>(wire).unwrap(),
            locations
        );
    }

    #[test]
    fn a_check_leaves_out_what_the_system_does_not_say() {
        let mut check = DiskFolderCheck {
            path: r"D:\Claude Manager Linux".into(),
            available_bytes: 5,
            file_system: "NTFS".into(),
            is_external: true,
            is_encrypted: None,
            has_other_users: false,
            existing: None,
        };
        assert_eq!(
            serde_json::to_value(&check).unwrap(),
            json!({"path": r"D:\Claude Manager Linux", "availableBytes": 5, "fileSystem": "NTFS",
                "isExternal": true})
        );
        check.is_encrypted = Some(false);
        check.has_other_users = true;
        let wire = serde_json::to_value(&check).unwrap();
        assert_eq!(wire["isEncrypted"], false);
        assert_eq!(wire["hasOtherUsers"], true);
        assert_eq!(
            serde_json::from_value::<DiskFolderCheck>(wire).unwrap(),
            check
        );
    }
}
