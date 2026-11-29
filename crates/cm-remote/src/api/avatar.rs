use std::fmt;

use cm_chat_proto::{ImageType, InstanceId};
use serde::{Deserialize, Serialize};

/// `account.avatar`: the account's picture as a phone shows it. `version` is the one the phone
/// keeps, if any: when it is still the account's, the picture is not sent again.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AccountAvatarQuery {
    pub account: InstanceId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
}

/// The account's picture now. No `version`: it has none (or the computer cannot read it), so the
/// phone shows the account's letter and colour. A `version` without `picture`: the phone's copy
/// is that very version.
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountAvatar {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub picture: Option<AvatarPicture>,
}

/// A square of at most [`AVATAR_SIDE`](super::limits::AVATAR_SIDE) pixels, without metadata, of
/// at most [`MAX_AVATAR_BYTES`](super::limits::MAX_AVATAR_BYTES) before base64.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AvatarPicture {
    pub media_type: ImageType,
    /// Its side in pixels.
    pub size: u32,
    /// Base64 of the file.
    pub data: String,
}

impl AccountAvatar {
    /// The account has no picture.
    pub fn none() -> Self {
        Self::default()
    }

    /// The phone's copy is the account's picture still.
    pub fn unchanged(version: impl Into<String>) -> Self {
        Self {
            version: Some(version.into()),
            picture: None,
        }
    }
}

impl fmt::Debug for AccountAvatar {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AccountAvatar")
            .field("version", &self.version)
            .field("picture", &self.picture)
            .finish()
    }
}

impl fmt::Debug for AvatarPicture {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("AvatarPicture")
            .field("media_type", &self.media_type)
            .field("size", &self.size)
            .field("encoded_bytes", &self.data.len())
            .finish()
    }
}
