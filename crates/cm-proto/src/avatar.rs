//! An account's picture: set from a file the app read, cleared, and fetched to show.

use serde::{Deserialize, Serialize};

/// The largest picture `instance.setAvatar` takes, as given (before base64).
pub const MAX_AVATAR_INPUT_BYTES: u64 = 10 * 1024 * 1024;
/// The side of the square the daemon keeps, in pixels.
pub const AVATAR_SIZE: u32 = 512;

/// `instance.setAvatar`: the picture as it was read, and the square of it to keep.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetInstanceAvatar {
    pub instance: String,
    /// Base64 of a PNG, JPEG, WebP or GIF file (its first frame) of at most
    /// [`MAX_AVATAR_INPUT_BYTES`].
    pub image: String,
    /// The square to keep, in the picture's own pixels once its orientation is applied (as a
    /// browser shows it). The largest centered square when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub crop: Option<AvatarCrop>,
}

impl std::fmt::Debug for SetInstanceAvatar {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SetInstanceAvatar")
            .field("instance", &self.instance)
            .field("encoded_bytes", &self.image.len())
            .field("crop", &self.crop)
            .finish()
    }
}

/// A square of a picture: its top left corner and side, in the picture's pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AvatarCrop {
    pub x: f64,
    pub y: f64,
    pub size: f64,
}

/// `instance.avatar`: the account's picture, `null` when it has none.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct InstanceAvatar {
    /// The version of these bytes, as the account's `avatar` names it once they are current.
    pub version: String,
    /// A [`AVATAR_SIZE`]-pixel square PNG as a `data:` URL.
    pub data_url: String,
}

impl std::fmt::Debug for InstanceAvatar {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("InstanceAvatar")
            .field("version", &self.version)
            .field("encoded_bytes", &self.data_url.len())
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn crop_is_optional_and_strict() {
        let params: SetInstanceAvatar =
            serde_json::from_value(json!({"instance": "Work", "image": "AAAA"})).unwrap();
        assert_eq!(params.crop, None);
        let params: SetInstanceAvatar = serde_json::from_value(json!({
            "instance": "Work", "image": "AAAA", "crop": {"x": 1.5, "y": 0, "size": 20}
        }))
        .unwrap();
        assert_eq!(
            params.crop,
            Some(AvatarCrop {
                x: 1.5,
                y: 0.0,
                size: 20.0
            })
        );
        assert!(
            serde_json::from_value::<SetInstanceAvatar>(
                json!({"instance": "Work", "image": "AAAA", "extra": 1})
            )
            .is_err()
        );
    }

    #[test]
    fn debug_leaves_the_picture_out() {
        let params = SetInstanceAvatar {
            instance: "Work".into(),
            image: "c2VjcmV0LXBpY3R1cmU=".into(),
            crop: None,
        };
        assert!(!format!("{params:?}").contains("c2VjcmV0"));
        let avatar = InstanceAvatar {
            version: "0123456789abcdef".into(),
            data_url: "data:image/png;base64,c2VjcmV0".into(),
        };
        assert!(!format!("{avatar:?}").contains("c2VjcmV0"));
    }
}
