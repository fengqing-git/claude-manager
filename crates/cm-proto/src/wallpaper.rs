//! The picture behind the app's interface: set from a file the app read, cleared, fetched to
//! show, and how it is shown (`prefs.update`).

use cm_model::WallpaperFit;
use serde::{Deserialize, Serialize};

/// The largest picture the wallpaper takes, as read from its file: 4K and 8K pictures saved
/// as PNG are often tens of megabytes. It travels in chunks (`wallpaper.uploadChunk`), as one
/// protocol frame holds at most 16 MiB.
pub const MAX_WALLPAPER_INPUT_BYTES: u64 = 50 * 1024 * 1024;
/// The most of a picture one `wallpaper.uploadChunk` carries, before base64; with base64 and
/// the request around it, a chunk stays well inside one frame.
pub const WALLPAPER_CHUNK_BYTES: u64 = 4 * 1024 * 1024;
/// The longest edge of the picture the daemon keeps, in pixels.
pub const WALLPAPER_MAX_EDGE: u32 = 5120;

/// `wallpaper.beginUpload`: how large the picture about to be sent is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BeginWallpaperUpload {
    /// Bytes of the file, 1 to [`MAX_WALLPAPER_INPUT_BYTES`].
    pub size: u32,
}

/// `wallpaper.beginUpload`: the upload the chunks and `wallpaper.set` name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct WallpaperUpload {
    pub upload: String,
}

/// `wallpaper.uploadChunk`: the next bytes of the picture, in order.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WallpaperChunk {
    pub upload: String,
    /// Where these bytes start in the file: everything before them was already sent.
    pub offset: u32,
    /// Base64 of 1 to [`WALLPAPER_CHUNK_BYTES`] bytes.
    pub data: String,
}

impl std::fmt::Debug for WallpaperChunk {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("WallpaperChunk")
            .field("upload", &self.upload)
            .field("offset", &self.offset)
            .field("encoded_bytes", &self.data.len())
            .finish()
    }
}

/// `wallpaper.set`: an upload whose every byte was sent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SetWallpaper {
    /// The upload holding a PNG, JPEG, WebP or GIF file (its first frame).
    pub upload: String,
}

/// `wallpaper.get`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct WallpaperQuery {
    /// The longest edge wanted, 256–16384 pixels; a larger picture is scaled down to it. The
    /// kept picture as it is when left out.
    pub max_edge: Option<u32>,
}

/// `wallpaper.get`: the picture, `null` without a wallpaper.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Wallpaper {
    /// The version of the kept picture, as the preferences' `wallpaper.version` names it once
    /// it is current, also when the picture here was scaled down from it.
    pub version: String,
    /// A JPEG as a `data:` URL.
    pub data_url: String,
    /// Of the picture sent here, in pixels.
    pub width: u32,
    pub height: u32,
}

impl std::fmt::Debug for Wallpaper {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Wallpaper")
            .field("version", &self.version)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("encoded_bytes", &self.data_url.len())
            .finish()
    }
}

/// Changes to how the wallpaper is shown; absent fields stay as they are. The picture changes
/// only through `wallpaper.set` and `wallpaper.clear`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct WallpaperPatch {
    pub dim: Option<u32>,
    pub blur: Option<u32>,
    pub fit: Option<WallpaperFit>,
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::method::Call;

    #[test]
    fn the_query_is_optional_and_strict() {
        let Call::WallpaperGet(query) = Call::decode("wallpaper.get", json!({})).unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(query.max_edge, None);
        let Call::WallpaperGet(query) =
            Call::decode("wallpaper.get", json!({"maxEdge": 2560})).unwrap()
        else {
            panic!("decoded the wrong method");
        };
        assert_eq!(query.max_edge, Some(2560));
        assert!(Call::decode("wallpaper.get", json!({"max_edge": 2560})).is_err());
        assert!(Call::decode("wallpaper.get", json!({"maxEdge": -1})).is_err());
        assert!(matches!(
            Call::decode("wallpaper.clear", Value::Null),
            Ok(Call::WallpaperClear(()))
        ));
        assert!(Call::decode("wallpaper.set", json!({"upload": "a", "path": "/x"})).is_err());
        assert!(Call::decode("wallpaper.set", json!({"image": "AAAA"})).is_err());
        assert!(Call::decode("wallpaper.beginUpload", json!({"size": -1})).is_err());
        let Call::WallpaperUploadChunk(chunk) = Call::decode(
            "wallpaper.uploadChunk",
            json!({"upload": "a", "offset": 4, "data": "AAAA"}),
        )
        .unwrap() else {
            panic!("decoded the wrong method");
        };
        assert_eq!(chunk.offset, 4);
    }

    #[test]
    fn a_patch_cannot_carry_a_version() {
        let patch: crate::PreferencesPatch = serde_json::from_value(json!({
            "wallpaper": {"version": "0123456789abcdef", "dim": 10, "fit": "center"}
        }))
        .unwrap();
        assert_eq!(
            patch.wallpaper,
            WallpaperPatch {
                dim: Some(10),
                blur: None,
                fit: Some(WallpaperFit::Center),
            }
        );
        let untouched: crate::PreferencesPatch = serde_json::from_value(json!({})).unwrap();
        assert_eq!(untouched.wallpaper, WallpaperPatch::default());
    }

    #[test]
    fn debug_leaves_the_picture_out() {
        let chunk = WallpaperChunk {
            upload: "a".into(),
            offset: 0,
            data: "c2VjcmV0LXBpY3R1cmU=".into(),
        };
        assert!(!format!("{chunk:?}").contains("c2VjcmV0"));
        let wallpaper = Wallpaper {
            version: "0123456789abcdef".into(),
            data_url: "data:image/jpeg;base64,c2VjcmV0".into(),
            width: 2,
            height: 1,
        };
        assert!(!format!("{wallpaper:?}").contains("c2VjcmV0"));
    }
}
