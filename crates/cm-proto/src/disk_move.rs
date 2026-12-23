//! Moving an account's Linux disk to another place (`instance.moveDisk`,
//! [`crate::disk_location`]).
//! How far it is stands in the account's state ([`crate::InstanceState::Moving`]), so a client
//! that comes later knows too; the events carry the bytes and how it ended.

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

use crate::disk_location::DiskTarget;
use crate::error::ApiError;

/// Parameters of `instance.moveDisk`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MoveDisk {
    /// UUID, slot, `claudeN`, or name.
    pub instance: String,
    pub to: DiskTarget,
}

/// What a move is doing, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DiskMoveStage {
    /// Another account's move is under way; they go one at a time.
    Waiting,
    /// Looking at the account and at the place its disk goes to.
    Preparing,
    Copying,
    /// Reading the copy back and comparing it with the original.
    Verifying,
    /// The copy becomes the account's disk.
    Switching,
    /// Starting the account once to see that it works from there, then stopping it.
    Confirming,
    /// Deleting the original.
    RemovingOld,
}

impl DiskMoveStage {
    /// Whether `instance.moveDisk.cancel` still calls the move off.
    pub fn is_cancellable(self) -> bool {
        matches!(
            self,
            Self::Waiting | Self::Preparing | Self::Copying | Self::Verifying
        )
    }
}

/// Data of `instance.moveDisk.progress`, at most four a second per account and once at every
/// change of stage.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiskMoveProgress {
    pub instance: InstanceId,
    pub stage: DiskMoveStage,
    /// Bytes of this stage done so far.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub done: u64,
    /// Bytes this stage handles: only what is written on the disk, not its full size. 0 while
    /// unknown.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub total: u64,
}

/// Data of `instance.moveDisk.ended`: every move that began ends with one, after the account's
/// state has changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiskMoveEnded {
    pub instance: InstanceId,
    /// The place it was in, and the one it was to go to.
    pub from: String,
    pub to: String,
    pub outcome: DiskMoveOutcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum DiskMoveOutcome {
    /// It is there now and works, and the original is gone.
    Moved {
        /// Bytes that came free on the disk it left; 0 when the original could not be deleted
        /// yet ([`OldDisk`]).
        #[cfg_attr(feature = "ts", ts(type = "number"))]
        freed: u64,
    },
    /// It is there now, but something the disk has no part in, such as a proxy that does not
    /// answer (`error`), kept it from starting once to check. The original stays until it next
    /// starts ([`OldDisk`]).
    NotChecked { error: ApiError },
    /// It is there now, but did not start from there (`error`). The original stays
    /// ([`OldDisk`]), and `instance.moveDisk.back` goes back to it.
    StartFailed { error: ApiError },
    /// It is still where it was (`error`: why), such as `disk_move_failed`.
    Failed { error: ApiError },
    /// It is still where it was: the person called the move off.
    Cancelled,
}

/// What stopped a move that failed with `disk_move_failed`: the error's `reason`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DiskMoveFailure {
    /// The copy is not the same as the original.
    Mismatch,
    /// The disk it was to go to went away.
    TargetLost,
    /// That disk is full.
    TargetFull,
    /// Reading or writing failed (`detail`: what the system said).
    Copy,
}

impl DiskMoveFailure {
    /// What `error` names, when it is a move's own.
    pub fn of(error: &ApiError) -> Option<Self> {
        match error.param("reason")? {
            "mismatch" => Some(Self::Mismatch),
            "target_lost" => Some(Self::TargetLost),
            "target_full" => Some(Self::TargetFull),
            "copy" => Some(Self::Copy),
            _ => None,
        }
    }
}

/// The files a move left where the disk was. The daemon deletes them by itself once the account
/// has started from where its disk is now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct OldDisk {
    /// The place they are in.
    pub path: String,
    /// What deleting them frees, as last measured.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub bytes: u64,
    /// The account has not started from where its disk is now, so going back to them loses
    /// nothing. `false` once it has: they only wait to be deleted then.
    pub can_go_back: bool,
    /// Another computer that has the account too used the disk there after the move, so they
    /// are that one's files now, which nobody deletes from here; going back means going on with
    /// them. Only present while true.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub is_used_elsewhere: bool,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::error::ErrorCode;

    const ACCOUNT: &str = "0190b8a0-0000-7000-8000-000000000001";

    #[test]
    fn only_what_changes_nothing_yet_can_be_called_off() {
        use DiskMoveStage::*;
        for stage in [Waiting, Preparing, Copying, Verifying] {
            assert!(stage.is_cancellable(), "{stage:?}");
        }
        for stage in [Switching, Confirming, RemovingOld] {
            assert!(!stage.is_cancellable(), "{stage:?}");
        }
    }

    #[test]
    fn a_move_names_the_account_and_where_to() {
        let params: MoveDisk = serde_json::from_value(json!({
            "instance": "claude1",
            "to": {"kind": "folder", "path": r"D:\"},
        }))
        .unwrap();
        assert_eq!(params.instance, "claude1");
        assert_eq!(
            params.to,
            DiskTarget::Folder {
                path: r"D:\".into()
            }
        );
    }

    #[test]
    fn an_end_says_what_became_of_the_disk() {
        let ended = |outcome| DiskMoveEnded {
            instance: ACCOUNT.parse().unwrap(),
            from: r"C:\data".into(),
            to: r"D:\Claude Manager Linux".into(),
            outcome,
        };
        let moved = serde_json::to_value(ended(DiskMoveOutcome::Moved { freed: 7 })).unwrap();
        assert_eq!(
            moved,
            json!({
                "instance": ACCOUNT,
                "from": r"C:\data",
                "to": r"D:\Claude Manager Linux",
                "outcome": {"kind": "moved", "freed": 7},
            })
        );
        let failed = ended(DiskMoveOutcome::Failed {
            error: ApiError::new(ErrorCode::DiskMoveFailed, "the copy differs")
                .with_param("reason", "mismatch"),
        });
        let wire = serde_json::to_value(&failed).unwrap();
        assert_eq!(wire["outcome"]["kind"], "failed");
        assert_eq!(wire["outcome"]["error"]["code"], "disk_move_failed");
        assert_eq!(
            serde_json::from_value::<DiskMoveEnded>(wire).unwrap(),
            failed
        );
    }
}
