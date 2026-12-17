//! Windows the app opens for official plugins (`docs/plugins.md`).
//!
//! A linked window shows another daemon the way the app shows this computer's. The plugin asks
//! for an endpoint ([`NEW_ENDPOINT`]), listens there and has the window opened
//! ([`OPEN_LINKED`]); each connection the window makes is one of the app's connections to its
//! daemon, which the plugin hands on both ways as it is. It serves the window's own program
//! alone ([`LinkedOpened::pid`]), and nobody before the answer said which that is.
//!
//! A floating window shows one of the plugin's pages in a corner of the screen, above all
//! others, also while the app is closed: `ui.open` opens a page whose placement is `floating`,
//! and [`CLOSE_FLOATING`] closes it.

use serde::{Deserialize, Serialize};

/// The permission for linked windows.
pub const LINKED_PERMISSION: &str = "windows.linked";
/// The permission for floating windows.
pub const FLOATING_PERMISSION: &str = "ui.floating";

/// `null` → [`NewEndpoint`], another one each time.
pub const NEW_ENDPOINT: &str = "official.windows.newEndpoint";
/// [`OpenLinked`] → [`LinkedOpened`], once the window's program took over.
pub const OPEN_LINKED: &str = "official.windows.openLinked";
/// [`CloseLinked`] → `null`, also when it is closed already.
pub const CLOSE_LINKED: &str = "official.windows.close";
/// [`LinkedClosed`], once for each window that opened, for the plugin that opened it alone.
/// Whoever subscribes first hears of the last few since its program started.
pub const LINKED_CLOSED: &str = "official.windows.closed";
/// [`CloseFloating`] → `null`, also when it is not open.
pub const CLOSE_FLOATING: &str = "official.ui.close";
/// [`FloatingClosed`], each time an open page is gone, for its plugin alone. Whoever subscribes
/// first hears of the pages that were open since its program started and no longer are.
pub const FLOATING_CLOSED: &str = "official.ui.closed";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewEndpoint {
    /// Where to listen, to be used as it is: the path of a Unix socket, or on Windows the whole
    /// name of a named pipe. For one window, and for ten minutes until that is asked for.
    pub endpoint: String,
    /// The version of the daemon's protocol that the window speaks: compare it with the other
    /// side before opening one.
    pub protocol: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenLinked {
    /// A [`NewEndpoint`] the plugin's own program listens at.
    pub endpoint: String,
    /// The window's title: 1 to 80 characters, shown as plain text.
    pub title: String,
    /// Whose computer the window shows, for the banner that stays in it: likewise.
    pub banner_label: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedOpened {
    pub id: String,
    /// The window's program: the only one to serve at the endpoint.
    pub pid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseLinked {
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedClosed {
    pub id: String,
    pub reason: WindowEnd,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseFloating {
    pub page: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FloatingClosed {
    pub page: String,
    pub reason: WindowEnd,
}

/// Why a window is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WindowEnd {
    /// The person closed it, or quit the app.
    ByPerson,
    /// The plugin closed it.
    ByPlugin,
    /// Its program or the app went away, or it never showed.
    Lost,
    /// From a later version.
    #[serde(other)]
    Unknown,
}

#[cfg(test)]
mod tests {
    use pretty_assertions::assert_eq;
    use serde_json::json;

    use super::*;
    use crate::{OFFICIAL_PREFIX, RESERVED_PERMISSIONS};

    #[test]
    fn every_name_is_kept_for_official_plugins() {
        for name in [
            NEW_ENDPOINT,
            OPEN_LINKED,
            CLOSE_LINKED,
            LINKED_CLOSED,
            CLOSE_FLOATING,
            FLOATING_CLOSED,
        ] {
            assert!(name.starts_with(OFFICIAL_PREFIX), "{name}");
        }
        for permission in [LINKED_PERMISSION, FLOATING_PERMISSION] {
            assert!(RESERVED_PERMISSIONS.contains(&permission), "{permission}");
        }
    }

    #[test]
    fn reads_and_writes_what_the_contract_shows() {
        let open: OpenLinked = serde_json::from_value(json!({
            "endpoint": "/run/w3c91e0", "title": "Ada's MacBook", "bannerLabel": "Ada"
        }))
        .expect("parameters");
        assert_eq!(open.banner_label, "Ada");
        assert_eq!(
            serde_json::to_value(LinkedClosed {
                id: "5f0c".to_owned(),
                reason: WindowEnd::ByPerson,
            })
            .expect("json"),
            json!({"id": "5f0c", "reason": "byPerson"})
        );
        // A reason this version does not know still reads.
        let later: FloatingClosed =
            serde_json::from_value(json!({"page": "call", "reason": "later"})).expect("an event");
        assert_eq!(later.reason, WindowEnd::Unknown);
    }
}
