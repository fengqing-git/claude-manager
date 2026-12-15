use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::validation::{ParseEnumError, ValidationError};

const MAX_DIM: u32 = 80;
const MAX_BLUR: u32 = 40;
/// Characters of a version: the first 8 bytes of the file's SHA-256, in lowercase hex.
const VERSION_LEN: usize = 16;

/// The picture behind the app's interface. The picture itself is `wallpaper.jpg` in the data
/// folder and describes this computer, so none of this is backed up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", default)]
pub struct WallpaperPreferences {
    /// Version of `wallpaper.jpg`, absent without a wallpaper. Changed only by
    /// `wallpaper.set`, `wallpaper.clear` and resetting the app.
    pub version: Option<String>,
    /// How far the picture recedes behind the interface, in percent (0–80).
    pub dim: u32,
    /// Blur of the picture, in CSS pixels (0–40).
    pub blur: u32,
    pub fit: WallpaperFit,
}

impl Default for WallpaperPreferences {
    fn default() -> Self {
        Self {
            version: None,
            dim: 30,
            blur: 20,
            fit: WallpaperFit::Fill,
        }
    }
}

impl WallpaperPreferences {
    pub fn validate(&self) -> Result<(), ValidationError> {
        if self.dim > MAX_DIM {
            return Err(ValidationError::Preference("wallpaper.dim"));
        }
        if self.blur > MAX_BLUR {
            return Err(ValidationError::Preference("wallpaper.blur"));
        }
        if let Some(version) = &self.version
            && !is_version(version)
        {
            return Err(ValidationError::Preference("wallpaper.version"));
        }
        Ok(())
    }
}

fn is_version(text: &str) -> bool {
    text.len() == VERSION_LEN
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

string_enum!(
    /// How the wallpaper meets the window: covering it, shown whole, or at its own size.
    WallpaperFit("wallpaper fit") {
        Fill => "fill",
        Fit => "fit",
        Center => "center",
    }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Preferences;

    #[test]
    fn defaults_to_no_picture_dimmed_and_blurred() {
        let wallpaper = Preferences::default().wallpaper;
        assert_eq!(wallpaper.version, None);
        assert_eq!((wallpaper.dim, wallpaper.blur), (30, 20));
        assert_eq!(wallpaper.fit, WallpaperFit::Fill);
        assert!(wallpaper.validate().is_ok());
        assert_eq!(
            serde_json::to_value(&wallpaper).unwrap(),
            serde_json::json!({"version": null, "dim": 30, "blur": 20, "fit": "fill"})
        );
    }

    #[test]
    fn preferences_saved_before_wallpapers_take_the_defaults() {
        let preferences: Preferences = serde_json::from_str(r#"{"menuBar":false}"#).unwrap();
        assert_eq!(preferences.wallpaper, WallpaperPreferences::default());
        let preferences: Preferences =
            serde_json::from_str(r#"{"wallpaper":{"fit":"center"}}"#).unwrap();
        assert_eq!(preferences.wallpaper.fit, WallpaperFit::Center);
        assert_eq!(preferences.wallpaper.dim, 30);
        assert!(serde_json::from_str::<Preferences>(r#"{"wallpaper":{"fit":"tile"}}"#).is_err());
    }

    #[test]
    fn refuses_values_out_of_range() {
        let refused = |wallpaper: WallpaperPreferences, key: &str| {
            let preferences = Preferences {
                wallpaper,
                ..Preferences::default()
            };
            let error = preferences.validate().unwrap_err();
            assert!(
                matches!(error, ValidationError::Preference(refused) if refused == key),
                "{error}"
            );
        };
        refused(
            WallpaperPreferences {
                dim: 81,
                ..WallpaperPreferences::default()
            },
            "wallpaper.dim",
        );
        refused(
            WallpaperPreferences {
                blur: 41,
                ..WallpaperPreferences::default()
            },
            "wallpaper.blur",
        );
        for version in [
            "0123456789ABCDEF",
            "0123456789abcde",
            "0123456789abcdefa",
            "../avatar.png",
        ] {
            refused(
                WallpaperPreferences {
                    version: Some(version.into()),
                    ..WallpaperPreferences::default()
                },
                "wallpaper.version",
            );
        }
        let edges = WallpaperPreferences {
            version: Some("0123456789abcdef".into()),
            dim: 80,
            blur: 40,
            fit: WallpaperFit::Fit,
        };
        assert!(edges.validate().is_ok());
    }
}
