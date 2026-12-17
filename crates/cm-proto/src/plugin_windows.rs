//! Windows the app opens for native plugins of Claude Manager's own developer
//! (`docs/plugins.md`, 〈浮動視窗〉 and 〈外接視窗〉): a page in a small window above all others, and
//! a linked window, which is the app's own program once more as a window onto a daemon the
//! plugin leads to. The app's shell follows them; its pages never hear of them.

use cm_model::{Appearance, LanguagePreference};
use serde::{Deserialize, Serialize};

use crate::app_store::PluginImage;

/// `plugin.windows` and the `plugin.windowsChanged` event: the windows that should be there,
/// whole. The shell opens those that are missing and closes the floating ones not named.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginWindows {
    /// Linked windows no program has taken over yet (`plugin.linkedWindow`).
    pub linked: Vec<LinkedWindowTarget>,
    pub floating: Vec<FloatingWindow>,
}

/// A linked window, by its id: 32 hexadecimal digits, new for each window.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkedWindowTarget {
    pub id: String,
}

/// One of a plugin's pages in a small window in a corner of the screen, above all others.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct FloatingWindow {
    /// 32 hexadecimal digits, new each time the page is opened: one opened again is another
    /// window.
    pub id: String,
    /// The plugin's id in the store.
    pub plugin: String,
    pub slug: String,
    /// The plugin's name, in the app's language.
    pub name: String,
    /// The page's `id` in the manifest.
    pub page: String,
    /// In the app's language.
    pub title: String,
    /// The page's size in logical pixels; the app adds a strip of its own above it.
    pub width: u32,
    pub height: u32,
    pub corner: FloatingCorner,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FloatingCorner {
    /// Where the system shows its own notifications: the top right on macOS, the bottom right
    /// on Windows.
    #[default]
    Auto,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// `plugin.windowClosed`: the floating window `id` is gone, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClosedFloatingWindow {
    pub id: String,
    pub reason: FloatingWindowEnd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum FloatingWindowEnd {
    /// The person closed it, or quit the app.
    ByPerson,
    /// The app could not open it.
    Lost,
}

/// `plugin.linkedWindow`: what the program that takes a linked window over needs to know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct LinkedWindow {
    /// Where the window's daemon answers, as a path `cm_platform::ipc::connect` takes.
    pub endpoint: String,
    /// The plugin's program, which alone may answer there.
    pub server_pid: u32,
    /// The plugin's id in the store.
    pub plugin: String,
    /// The plugin's name, in the app's language.
    pub name: String,
    pub icon: Option<PluginImage>,
    pub title: String,
    /// Whose computer the window shows: the banner says so for as long as it is open.
    pub banner_label: String,
    /// This computer's settings, which the window follows instead of the other computer's.
    pub appearance: Appearance,
    pub language: LanguagePreference,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn says_what_the_shell_reads() {
        let windows = PluginWindows {
            linked: vec![LinkedWindowTarget {
                id: "5f0c8a527c1e4b0e9a562d4c1f7b9e10".into(),
            }],
            floating: vec![FloatingWindow {
                id: "c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60".into(),
                plugin: "0f8fad5b-d9cb-469f-a165-70867728950e".into(),
                slug: "weather".into(),
                name: "Weather".into(),
                page: "storm".into(),
                title: "Storm".into(),
                width: 380,
                height: 196,
                corner: FloatingCorner::Auto,
            }],
        };
        assert_eq!(
            serde_json::to_value(&windows).unwrap(),
            json!({
                "linked": [{"id": "5f0c8a527c1e4b0e9a562d4c1f7b9e10"}],
                "floating": [{
                    "id": "c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60",
                    "plugin": "0f8fad5b-d9cb-469f-a165-70867728950e",
                    "slug": "weather",
                    "name": "Weather",
                    "page": "storm",
                    "title": "Storm",
                    "width": 380,
                    "height": 196,
                    "corner": "auto"
                }]
            })
        );
        assert_eq!(
            serde_json::to_value(FloatingCorner::BottomRight).unwrap(),
            json!("bottomRight")
        );
    }

    #[test]
    fn reads_what_became_of_a_window() {
        let id = "c2d7a1b04f6e4f0d8a3b5e9c7d1f2a60";
        for (reason, expected) in [
            ("byPerson", FloatingWindowEnd::ByPerson),
            ("lost", FloatingWindowEnd::Lost),
        ] {
            let closed: ClosedFloatingWindow =
                serde_json::from_value(json!({"id": id, "reason": reason})).unwrap();
            assert_eq!((closed.id.as_str(), closed.reason), (id, expected));
        }
        for refused in [
            json!({"id": id}),
            json!({"id": id, "reason": "byPlugin"}),
            json!({"id": id, "reason": "lost", "page": "storm"}),
        ] {
            let closed = serde_json::from_value::<ClosedFloatingWindow>(refused.clone());
            assert!(closed.is_err(), "{refused}");
        }
    }
}
