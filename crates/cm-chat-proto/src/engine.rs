//! Whose sign-in a conversation's Claude Code works with (`docs/engines.md`).

use serde::{Deserialize, Serialize};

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
