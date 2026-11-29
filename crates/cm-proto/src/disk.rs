//! What Claude Manager's data takes up on disk (`system.diskUsage`).

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

/// Bytes actually allocated, by category. A copy-on-write clone (an account's Linux disk is
/// one of its base image) counts only the blocks it does not share, so the categories add up
/// to roughly what the data takes on the volume. Byte counts are JSON numbers, exact below
/// 2^53.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DiskUsage {
    /// Linux base images.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub linux_images: u64,
    /// Downloads waiting to be resumed.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub downloads: u64,
    /// The background service's logs.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub logs: u64,
    /// Data on its way to being erased.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub trash: u64,
    /// Conversations pooled between accounts.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub conversations: u64,
    /// Everything else in the data folder, such as the settings database.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub other: u64,
    /// One entry per account, in display order.
    pub accounts: Vec<AccountDiskUsage>,
    /// Something could not be measured (no permission, or it took too long); the sizes are
    /// then lower bounds.
    pub is_partial: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct AccountDiskUsage {
    pub instance: InstanceId,
    /// The account's Linux: its disk and the files beside it.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub linux: u64,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn sizes_are_plain_numbers_in_camel_case() {
        let instance = InstanceId::generate();
        let usage = DiskUsage {
            linux_images: 1_194_000_000,
            accounts: vec![AccountDiskUsage {
                instance,
                linux: 3_400_000_000,
            }],
            ..DiskUsage::default()
        };
        let value = serde_json::to_value(&usage).unwrap();
        assert_eq!(value["linuxImages"], json!(1_194_000_000_u64));
        assert_eq!(value["accounts"][0]["instance"], json!(instance));
        assert_eq!(value["accounts"][0]["linux"], json!(3_400_000_000_u64));
        assert_eq!(value["isPartial"], json!(false));
        assert_eq!(serde_json::from_value::<DiskUsage>(value).unwrap(), usage);
    }
}
