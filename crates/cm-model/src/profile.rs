use std::fmt;

use serde::{Deserialize, Serialize};

/// Production and development builds keep fully separate data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "lowercase")]
pub enum Profile {
    Prod,
    Dev,
}

impl Profile {
    /// Bundle-style identifier that names the data, log, and Keychain locations.
    pub fn app_id(self) -> &'static str {
        match self {
            Self::Prod => "dev.zoe.claude-manager",
            Self::Dev => "dev.zoe.claude-manager.dev",
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Prod => "prod",
            Self::Dev => "dev",
        }
    }
}

impl fmt::Display for Profile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}
