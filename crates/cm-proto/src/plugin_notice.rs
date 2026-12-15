//! The `plugin.notified` event: a notification a plugin sent with `notify.send`, for the app to
//! show as the plugin's.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

/// Most characters of a plugin's name, as its manifest may have it.
pub const MAX_PLUGIN_NAME_CHARS: usize = 40;
/// Most characters of a plugin notification's title.
pub const MAX_PLUGIN_NOTICE_TITLE_CHARS: usize = 100;
/// Most characters of a plugin notification's text.
pub const MAX_PLUGIN_NOTICE_BODY_CHARS: usize = 1000;

/// A notification a plugin sent. Its title and text are the plugin's own words, cleaned into
/// plain text within the limits above (`cm_model::plain_text`): show them as plain text, always
/// beside the plugin's name, never as the app's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct PluginNotice {
    /// Its id in the store, for the other `plugin.*` methods.
    pub plugin: String,
    pub slug: String,
    /// As its manifest names it.
    pub name: String,
    /// One line.
    pub title: String,
    /// Its lines; may be empty.
    pub body: String,
    /// The page a click opens: the first its manifest declares, `None` without any.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub page: Option<String>,
    pub at: Timestamp,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn leaves_out_a_page_it_has_not() {
        let notice = PluginNotice {
            plugin: "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10".into(),
            slug: "quota-alert".into(),
            name: "Quota alert".into(),
            title: "Almost out".into(),
            body: String::new(),
            page: None,
            at: "2026-12-12T08:00:00Z".parse().unwrap(),
        };
        let value = serde_json::to_value(&notice).unwrap();
        assert_eq!(
            value,
            json!({
                "plugin": "0193e4f2-7c1e-7b0e-9a56-2d4c1f7b9e10",
                "slug": "quota-alert",
                "name": "Quota alert",
                "title": "Almost out",
                "body": "",
                "at": "2026-12-12T08:00:00Z",
            })
        );
        assert_eq!(
            serde_json::from_value::<PluginNotice>(value).unwrap(),
            notice
        );
    }
}
