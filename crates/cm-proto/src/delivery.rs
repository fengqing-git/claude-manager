//! Account copies the company delivers through the Claude Manager server.

use cm_model::InstanceId;
use serde::{Deserialize, Serialize};

use crate::error::ApiError;

/// Data of the `delivery.changed` event: how one delivered account copy is coming along.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DeliveryUpdate {
    /// The delivery's id on the server.
    pub id: String,
    /// The file name the admin uploaded, such as `Work 2026-11-16.cmaccount`.
    pub file_name: String,
    pub state: DeliveryState,
    /// While downloading: how much has arrived, 0–100. At most four updates a second.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub percent: Option<u8>,
    /// Once imported: the new account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub instance: Option<InstanceId>,
    /// Once imported: the new account's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub account_name: Option<String>,
    /// When it failed: why. It is tried again at a later check, up to the server's limit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub error: Option<ApiError>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum DeliveryState {
    Downloading,
    Importing,
    Imported,
    Failed,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::ErrorCode;

    #[test]
    fn updates_have_the_documented_shape() {
        let instance = InstanceId::generate();
        let imported = DeliveryUpdate {
            id: "4f1c".into(),
            file_name: "Work.cmaccount".into(),
            state: DeliveryState::Imported,
            percent: None,
            instance: Some(instance),
            account_name: Some("Work".into()),
            error: None,
        };
        assert_eq!(
            serde_json::to_value(&imported).unwrap(),
            json!({"id": "4f1c", "fileName": "Work.cmaccount", "state": "imported",
                   "instance": instance, "accountName": "Work"})
        );
        let failed = DeliveryUpdate {
            state: DeliveryState::Failed,
            instance: None,
            account_name: None,
            error: Some(ApiError::new(ErrorCode::NotEnoughDisk, "full")),
            ..imported
        };
        let value = serde_json::to_value(&failed).unwrap();
        assert_eq!(value["error"]["code"], "not_enough_disk");
        assert_eq!(
            serde_json::from_value::<DeliveryUpdate>(value).unwrap(),
            failed
        );
    }
}
