use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::ParseEnumError;

/// Which of the account's sign-ins its conversations and 協作 work with when they choose none
/// (`docs/engines.md`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ClaudeEngineSetting {
    /// The one that is signed in; Claude Code's own when both are.
    #[default]
    Auto,
    Cli,
    Desktop,
}

impl ClaudeEngineSetting {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Cli => "cli",
            Self::Desktop => "desktop",
        }
    }
}

impl FromStr for ClaudeEngineSetting {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        [Self::Auto, Self::Cli, Self::Desktop]
            .into_iter()
            .find(|setting| setting.as_str() == value)
            .ok_or_else(|| ParseEnumError {
                kind: "Claude engine",
                value: value.to_owned(),
            })
    }
}

impl fmt::Display for ClaudeEngineSetting {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_it_writes_and_defaults_to_auto() {
        for setting in [
            ClaudeEngineSetting::Auto,
            ClaudeEngineSetting::Cli,
            ClaudeEngineSetting::Desktop,
        ] {
            assert_eq!(setting.as_str().parse(), Ok(setting));
            assert_eq!(serde_json::to_value(setting).unwrap(), setting.as_str());
        }
        assert_eq!(ClaudeEngineSetting::default(), ClaudeEngineSetting::Auto);
        assert!("terminal".parse::<ClaudeEngineSetting>().is_err());
    }
}
