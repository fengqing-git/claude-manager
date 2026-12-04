//! Whose sign-in a conversation's Claude Code works with (`docs/engines.md`).

use serde::{Deserialize, Serialize};

use crate::id::InstanceId;

/// The two sign-ins an account can have: Claude Code's own, or the one Claude Desktop is signed
/// in with, for which Claude Code was authorized once.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum ClaudeEngine {
    Cli,
    Desktop,
}

impl ClaudeEngine {
    pub const ALL: [Self; 2] = [Self::Cli, Self::Desktop];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Cli => "cli",
            Self::Desktop => "desktop",
        }
    }

    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|engine| engine.as_str() == word)
    }
}

/// A [`ClaudeEngine`] as a phone reads it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
#[serde(rename_all = "camelCase")]
pub enum EngineId {
    Cli,
    Desktop,
    /// One a newer computer added.
    #[default]
    #[serde(other)]
    Unknown,
}

impl From<ClaudeEngine> for EngineId {
    fn from(engine: ClaudeEngine) -> Self {
        match engine {
            ClaudeEngine::Cli => Self::Cli,
            ClaudeEngine::Desktop => Self::Desktop,
        }
    }
}

/// How one of an account's sign-ins stands, as a phone reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineStanding {
    Ready,
    /// Claude Desktop's account, for which Claude Code is authorized once, at the computer.
    NeedsAuthorization,
    /// The sign-in ended: it needs a new one, at the computer.
    Ended,
    SignedOut,
    #[default]
    #[serde(other)]
    Unknown,
}

/// What stands before a sign-in, where signing in would not help.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EngineObstacle {
    /// The account's Linux sets an API key or a token, which comes before any sign-in.
    Key,
    /// Its `~/.claude` is a link.
    Link,
    /// Its `~/.claude-desktop` is something else.
    Taken,
    #[default]
    #[serde(other)]
    Unknown,
}

/// Why no conversation starts with a sign-in until the person does something at the computer.
/// Only a phone is told it this way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EngineBlock {
    pub account: InstanceId,
    #[serde(default, deserialize_with = "crate::lenient::or_unknown")]
    pub engine: EngineId,
    #[serde(default, deserialize_with = "crate::lenient::or_unknown")]
    pub state: EngineStanding,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<EngineObstacle>,
    /// Whose sign-in it is, masked: never the whole address.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identity: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_words_are_the_wires() {
        for engine in ClaudeEngine::ALL {
            assert_eq!(serde_json::to_value(engine).unwrap(), engine.as_str());
            assert_eq!(ClaudeEngine::from_word(engine.as_str()), Some(engine));
        }
        assert_eq!(ClaudeEngine::from_word("auto"), None);
        assert!(serde_json::from_str::<ClaudeEngine>("\"auto\"").is_err());
    }
}
