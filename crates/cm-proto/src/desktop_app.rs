use cm_model::{DesktopApp, InstanceId};
use serde::{Deserialize, Serialize};

/// Parameters of `desktop.open`: a desktop app in the account's Linux, Claude Desktop or
/// Google Chrome. Starts the account and installs the app when needed; its
/// windows then travel as `cm-desktop-wire` messages in DATA frames, both ways.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenDesktopApp {
    pub instance: String,
    /// Which app: Claude Desktop when left out, as every request for it is, so older daemons
    /// still take it.
    #[serde(default, skip_serializing_if = "DesktopApp::is_claude")]
    #[cfg_attr(feature = "ts", ts(as = "Option<DesktopApp>", optional))]
    pub app: DesktopApp,
}

/// A desktop app of an account that this computer is to show: the `desktop.wanted` event, and
/// each one still waiting in [`crate::Snapshot::desktop_wanted`]. The client that shows
/// desktop apps opens it (`desktop.open`) or brings it forward.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopWanted {
    pub instance: InstanceId,
    pub app: DesktopApp,
    /// Only programs in the account's Linux asked, not the person: the client offers to open
    /// it rather than opening it by itself.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    #[cfg_attr(feature = "ts", ts(as = "Option<bool>", optional))]
    pub from_guest: bool,
}

/// Which browser the accounts use: the `browser.guest` event, and
/// [`crate::Snapshot::guest_browser`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct GuestBrowserState {
    /// Google Chrome in each account's Linux, shown as a desktop app of its own: the team
    /// browser the server turned on for whoever is signed in. Otherwise this computer's
    /// account browser.
    pub is_active: bool,
}

/// Result of `desktop.open`: `progress` and `desktopInstalling` events while the account starts
/// and the app installs, then `ready` and the bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct DesktopAppOpened {}

/// How far an installation of a desktop app in Linux is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct DesktopInstallProgress {
    /// Bytes Linux downloaded through the proxy so far.
    #[cfg_attr(feature = "ts", ts(type = "number"))]
    pub received: u64,
    /// The download's size when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional, type = "number"))]
    pub total: Option<u64>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn open_takes_only_the_account_and_the_app() {
        let params: OpenDesktopApp =
            serde_json::from_value(json!({"instance": "claude2"})).unwrap();
        assert_eq!(params.instance, "claude2");
        assert_eq!(params.app, DesktopApp::Claude);
        assert_eq!(
            serde_json::to_value(&params).unwrap(),
            json!({"instance": "claude2"}),
            "Claude Desktop is asked for as before"
        );
        let chrome = OpenDesktopApp {
            app: DesktopApp::Chrome,
            ..params
        };
        let wire = serde_json::to_value(&chrome).unwrap();
        assert_eq!(wire, json!({"instance": "claude2", "app": "chrome"}));
        assert_eq!(
            serde_json::from_value::<OpenDesktopApp>(wire).unwrap(),
            chrome
        );
        for refused in [
            json!({"instance": "c", "argv": ["sh"]}),
            json!({"instance": "c", "app": "firefox"}),
            json!({"instance": "c", "app": null}),
        ] {
            assert!(
                serde_json::from_value::<OpenDesktopApp>(refused.clone()).is_err(),
                "{refused}"
            );
        }
    }

    #[test]
    fn a_wanted_app_names_the_account_and_the_app_alone() {
        let instance = InstanceId::generate();
        let wanted = DesktopWanted {
            instance,
            app: DesktopApp::Chrome,
            from_guest: false,
        };
        assert_eq!(
            serde_json::to_value(wanted).unwrap(),
            json!({"instance": instance, "app": "chrome"})
        );
        let asked_in_linux = DesktopWanted {
            from_guest: true,
            ..wanted
        };
        assert_eq!(
            serde_json::to_value(asked_in_linux).unwrap(),
            json!({"instance": instance, "app": "chrome", "fromGuest": true})
        );
    }

    #[test]
    fn progress_leaves_out_an_unknown_total() {
        let progress = DesktopInstallProgress {
            received: 5,
            total: None,
        };
        assert_eq!(
            serde_json::to_value(progress).unwrap(),
            json!({"received": 5})
        );
    }
}
