use std::fmt;

use serde::{Deserialize, Serialize};

/// A graphical app inside an account's Linux that this computer shows as an app of its own.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum DesktopApp {
    /// Claude Desktop.
    #[default]
    Claude,
    /// Google Chrome, the account's web browser.
    Chrome,
}

impl DesktopApp {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Chrome => "chrome",
        }
    }

    /// For `skip_serializing_if`: a request for Claude Desktop is sent as before there was a
    /// choice, which older daemons accept.
    pub fn is_claude(&self) -> bool {
        *self == Self::Claude
    }
}

impl fmt::Display for DesktopApp {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_wire_names_the_app_and_defaults_to_claude() {
        for app in [DesktopApp::Claude, DesktopApp::Chrome] {
            assert_eq!(serde_json::to_value(app).unwrap(), app.as_str());
        }
        assert_eq!(DesktopApp::default(), DesktopApp::Claude);
        assert!(DesktopApp::Claude.is_claude());
        assert!(!DesktopApp::Chrome.is_claude());
    }
}
