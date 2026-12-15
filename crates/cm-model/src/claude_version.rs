use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// A Claude Code release an account is held to (`docs/instance.md`〈Claude Code 的版本〉):
/// `major.minor.patch` in plain digits. A new choice must be at least [`ClaudeVersion::MINIMUM`],
/// the oldest the in-app chat runs with ([`ClaudeVersion::parse`]); one already stored or sent
/// is read by its format alone ([`ClaudeVersion::read`], and deserializing), so a later, higher
/// minimum never turns an existing pin into the latest. An account without one follows the
/// latest release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(type = "string"))]
#[serde(try_from = "String", into = "String")]
pub struct ClaudeVersion {
    major: u32,
    minor: u32,
    patch: u32,
}

/// Longer parts are no release number; it also keeps every part within `u32`.
const MAX_PART_DIGITS: usize = 6;

/// What the user may type for "no fixed version".
pub const LATEST_CLAUDE_VERSION: &str = "latest";

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ClaudeVersionError {
    #[error("a Claude Code version looks like 2.1.325")]
    Format,
    #[error("Claude Code {version} is older than {minimum}, the oldest Claude Manager supports")]
    TooOld {
        version: ClaudeVersion,
        minimum: ClaudeVersion,
    },
}

impl ClaudeVersion {
    /// The oldest release accepted: the in-app chat needs it (`cm-chat`'s `is_supported_cli`).
    pub const MINIMUM: ClaudeVersion = ClaudeVersion {
        major: 2,
        minor: 1,
        patch: 325,
    };

    /// The oldest release a plugin's conversation starts on: the flags that keep it to reading a
    /// folder were tried on this one (`docs/plugins.md`〈插件開的對話〉).
    pub const PLUGIN_CHATS: ClaudeVersion = ClaudeVersion {
        major: 2,
        minor: 1,
        patch: 340,
    };

    /// A new choice: `2.1.325`, without spaces around it, leading zeros, a `v` or a suffix; at
    /// least [`Self::MINIMUM`].
    pub fn parse(text: &str) -> Result<Self, ClaudeVersionError> {
        let version = Self::read(text)?;
        if version < Self::MINIMUM {
            return Err(ClaudeVersionError::TooOld {
                version,
                minimum: Self::MINIMUM,
            });
        }
        Ok(version)
    }

    /// A version already chosen, as stored or sent: the format alone, whatever its age.
    pub fn read(text: &str) -> Result<Self, ClaudeVersionError> {
        Self::parse_format(text)
    }

    /// A new choice: a pinned version ([`Self::parse`]), or `None` for `latest` (in any case)
    /// and empty text.
    pub fn parse_choice(text: &str) -> Result<Option<Self>, ClaudeVersionError> {
        let text = text.trim();
        if text.is_empty() || text.eq_ignore_ascii_case(LATEST_CLAUDE_VERSION) {
            return Ok(None);
        }
        Self::parse(text).map(Some)
    }

    /// The version at the start of what `claude --version` prints (`2.1.325 (Claude Code)`),
    /// whatever its age; `None` for anything else.
    pub fn from_cli_output(output: &str) -> Option<Self> {
        let word = output.split_whitespace().next()?;
        Self::parse_format(word).ok()
    }

    fn parse_format(text: &str) -> Result<Self, ClaudeVersionError> {
        let mut parts = text.split('.');
        let mut number = || {
            let part = parts.next().ok_or(ClaudeVersionError::Format)?;
            let is_canonical = !part.is_empty()
                && part.len() <= MAX_PART_DIGITS
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (part == "0" || !part.starts_with('0'));
            if !is_canonical {
                return Err(ClaudeVersionError::Format);
            }
            part.parse::<u32>().map_err(|_| ClaudeVersionError::Format)
        };
        let version = Self {
            major: number()?,
            minor: number()?,
            patch: number()?,
        };
        if parts.next().is_some() {
            return Err(ClaudeVersionError::Format);
        }
        Ok(version)
    }
}

impl fmt::Display for ClaudeVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)
    }
}

impl FromStr for ClaudeVersion {
    type Err = ClaudeVersionError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        Self::read(text)
    }
}

impl TryFrom<String> for ClaudeVersion {
    type Error = ClaudeVersionError;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::read(&text)
    }
}

impl From<ClaudeVersion> for String {
    fn from(version: ClaudeVersion) -> Self {
        version.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_releases_from_the_minimum_on() {
        for text in [
            "2.1.325", "2.1.326", "2.1.1000", "2.2.0", "3.0.0", "10.20.30",
        ] {
            let version = ClaudeVersion::parse(text).unwrap();
            assert_eq!(version.to_string(), text);
        }
        assert_eq!(ClaudeVersion::MINIMUM.to_string(), "2.1.325");
    }

    #[test]
    fn refuses_versions_older_than_the_minimum() {
        for text in ["2.1.324", "2.0.999", "1.9.999", "0.0.0"] {
            assert!(
                matches!(
                    ClaudeVersion::parse(text),
                    Err(ClaudeVersionError::TooOld { minimum, .. }) if minimum == ClaudeVersion::MINIMUM
                ),
                "{text}"
            );
        }
    }

    #[test]
    fn refuses_anything_but_three_plain_numbers() {
        for text in [
            "",
            "2",
            "2.1",
            "2.1.",
            ".2.1",
            "2.1.325.1",
            "v2.1.325",
            "2.1.325-beta",
            "2.1.325 ",
            " 2.1.325",
            "2.01.325",
            "02.1.325",
            "2.1.0325",
            "2.1.x",
            "2.1.3a",
            "2..325",
            "2.1.1234567",
            "２.１.３２５",
            "2.1.325;reboot",
            "2.1.$(id)",
            "latest",
            "stable",
        ] {
            assert_eq!(
                ClaudeVersion::parse(text),
                Err(ClaudeVersionError::Format),
                "{text:?}"
            );
        }
    }

    #[test]
    fn latest_or_nothing_follows_the_latest_release() {
        for text in ["latest", "LATEST", " Latest ", ""] {
            assert_eq!(ClaudeVersion::parse_choice(text), Ok(None), "{text:?}");
        }
        assert_eq!(
            ClaudeVersion::parse_choice(" 2.1.330 ").unwrap(),
            Some(ClaudeVersion::parse("2.1.330").unwrap())
        );
        assert!(ClaudeVersion::parse_choice("stable").is_err());
        assert!(ClaudeVersion::parse_choice("2.1.300").is_err());
    }

    #[test]
    fn reads_the_version_claude_prints() {
        let read = |text: &str| ClaudeVersion::from_cli_output(text).map(|v| v.to_string());
        assert_eq!(read("2.1.325 (Claude Code)\n").as_deref(), Some("2.1.325"));
        assert_eq!(read("2.1.300 (Claude Code)").as_deref(), Some("2.1.300"));
        assert_eq!(read("  2.1.331\n").as_deref(), Some("2.1.331"));
        assert_eq!(read("command not found"), None);
        assert_eq!(read(""), None);
    }

    #[test]
    fn orders_by_number_not_by_text() {
        let version = |text: &str| ClaudeVersion::parse(text).unwrap();
        assert!(version("2.1.1000") > version("2.1.999"));
        assert!(version("2.2.0") > version("2.1.999"));
    }

    #[test]
    fn travels_as_text_and_only_its_format_is_checked_when_read() {
        let version = ClaudeVersion::parse("2.1.330").unwrap();
        assert_eq!(serde_json::to_value(version).unwrap(), "2.1.330");
        assert_eq!(
            serde_json::from_value::<ClaudeVersion>("2.1.330".into()).unwrap(),
            version
        );
        // Chosen when the minimum was lower: kept, not turned into the latest.
        let older = serde_json::from_value::<ClaudeVersion>("2.1.300".into()).unwrap();
        assert_eq!(older.to_string(), "2.1.300");
        assert_eq!(ClaudeVersion::read("2.1.300"), Ok(older));
        assert_eq!("2.1.300".parse::<ClaudeVersion>(), Ok(older));
        assert!(ClaudeVersion::parse("2.1.300").is_err());
        assert!(serde_json::from_value::<ClaudeVersion>("2.1".into()).is_err());
        assert!(serde_json::from_value::<ClaudeVersion>("latest".into()).is_err());
    }
}
