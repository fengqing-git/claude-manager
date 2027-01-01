use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::ParseEnumError;

/// Whose agent a conversation is with: Claude Code, OpenAI's Codex, or Google's Antigravity. A
/// conversation keeps its own for good. An account has at least one of them.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize,
)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub enum Provider {
    #[default]
    Claude,
    Codex,
    Antigravity,
}

impl Provider {
    /// Also the order in which they are listed, and in which one is picked where nobody chose.
    pub const ALL: [Self; 3] = [Self::Claude, Self::Codex, Self::Antigravity];

    /// The word in the protocol, the database and settings.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "antigravity",
        }
    }

    /// Its own program, by which people start it: `claude2`, `codex2` and `agy2` open it in the
    /// account of that slot.
    pub const fn command(self) -> &'static str {
        match self {
            Self::Claude => "claude",
            Self::Codex => "codex",
            Self::Antigravity => "agy",
        }
    }

    /// As people read it, in every language.
    pub const fn name(self) -> &'static str {
        match self {
            Self::Claude => "Claude",
            Self::Codex => "Codex",
            Self::Antigravity => "Antigravity",
        }
    }

    /// What the crew calls it as a worker of the account called `account`: where that `has_other`
    /// agents too, each says which it is.
    pub fn worker_name(self, account: &str, has_other: bool) -> String {
        if has_other {
            format!("{account} · {}", self.name())
        } else {
            account.to_owned()
        }
    }

    /// Left out of what is written, so that Claude's reads as it always did.
    pub fn is_claude(&self) -> bool {
        *self == Self::Claude
    }
}

impl FromStr for Provider {
    type Err = ParseEnumError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|provider| provider.as_str() == value)
            .ok_or_else(|| ParseEnumError {
                kind: "provider",
                value: value.to_owned(),
            })
    }
}

impl fmt::Display for Provider {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_back_what_it_writes_and_defaults_to_claude() {
        for provider in Provider::ALL {
            assert_eq!(provider.as_str().parse(), Ok(provider));
            assert_eq!(serde_json::to_value(provider).unwrap(), provider.as_str());
        }
        assert_eq!(Provider::default(), Provider::Claude);
        assert!(Provider::Claude.is_claude() && !Provider::Codex.is_claude());
        assert!("openai".parse::<Provider>().is_err());
        assert!("agy".parse::<Provider>().is_err(), "that is its command");
    }

    #[test]
    fn a_command_is_the_name_of_the_program() {
        let commands = Provider::ALL.map(Provider::command);
        assert_eq!(commands, ["claude", "codex", "agy"]);
    }

    #[test]
    fn of_an_account_with_several_each_says_which_it_is() {
        let names = |has_other| Provider::ALL.map(|own| own.worker_name("Work", has_other));
        assert_eq!(
            names(true),
            ["Work · Claude", "Work · Codex", "Work · Antigravity"]
        );
        assert_eq!(names(false), ["Work"; 3]);
    }
}
