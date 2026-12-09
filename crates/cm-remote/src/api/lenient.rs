use cm_chat_proto::PermissionModeId;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use super::error::ApiError;

/// Reads a value the computer sent; one this version cannot read becomes its `Unknown`, so that
/// what holds it still reads.
pub(crate) fn or_unknown<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned + Default,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

/// A mode the computer named; one this version cannot read is `Unknown`.
pub(crate) fn or_unknown_mode<'de, D>(deserializer: D) -> Result<PermissionModeId, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).unwrap_or(PermissionModeId::Unknown))
}

/// A refusal the computer put inside an answer; one this version cannot read is `internal`,
/// so that the answer around it still reads.
pub(crate) fn error_or_internal<'de, D>(deserializer: D) -> Result<Option<ApiError>, D::Error>
where
    D: Deserializer<'de>,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.map(|value| serde_json::from_value(value).unwrap_or(ApiError::Internal)))
}

/// Reads a value the computer sent of a type with no `Unknown`: one this version cannot read
/// becomes `None`, so that what holds it still reads.
pub(crate) fn or_none<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: DeserializeOwned,
{
    let value = Option::<Value>::deserialize(deserializer)?;
    Ok(value.and_then(|value| serde_json::from_value(value).ok()))
}
