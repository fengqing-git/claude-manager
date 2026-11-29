use serde::{Deserialize, Serialize};

/// Parameters of `desktop.open`: Claude Desktop in the account's Linux. Starts the account
/// and installs Claude Desktop when needed; its windows then travel as `cm-desktop-wire`
/// messages in DATA frames, both ways.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct OpenDesktopApp {
    pub instance: String,
}

/// Result of `desktop.open`: `progress` and `desktopInstalling` events while the account starts
/// and Claude Desktop installs, then `ready` and the bytes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct DesktopAppOpened {}

/// How far an installation of Claude Desktop in Linux is.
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
    fn open_takes_only_the_account() {
        let params: OpenDesktopApp =
            serde_json::from_value(json!({"instance": "claude2"})).unwrap();
        assert_eq!(params.instance, "claude2");
        assert!(
            serde_json::from_value::<OpenDesktopApp>(json!({"instance": "c", "argv": ["sh"]}))
                .is_err()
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
