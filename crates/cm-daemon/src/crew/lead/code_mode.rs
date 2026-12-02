//! Code Mode, an option of the account (`claude_launch`): Claude Code resumes a conversation that
//! was started in it only with it on, whatever account resumes it, and refuses in words of its own
//! otherwise (2.1.333); one that was started without goes on without. So what a goal's
//! conversation was started with is kept (`<goal>.started`), and goes along to the next lead.
//!
//! What is not known (a goal of an earlier version, an option Claude Code did not take up) is
//! tried the account's way, and once the other way round when Claude Code refuses. Where it asks
//! whether to turn Code Mode on, nobody is there to answer: the same. What it says then is what
//! the goal says.

use serde::{Deserialize, Serialize};

use super::files::{self, Kind};
use super::{Leads, Slot, lock};
use crate::chat::handle::ClaudeStuck;
use crate::daemon::Daemon;
use cm_model::InstanceId;

const OPTION: &str = "code-mode";
const VARIABLE: &str = "CLAUDE_CODE_EXPERIMENTAL_CODE_MODE";
const MAX_BYTES: usize = 1024;

/// How one start of a goal's conversation goes about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::crew) struct CodeMode {
    /// On for this start.
    pub(in crate::crew) is_on: bool,
    /// The account's own option.
    is_option: bool,
    /// The other way round than it was tried first.
    pub(super) is_second: bool,
}

/// Tried the other way round, after Claude Code refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Second {
    account: InstanceId,
    is_on: bool,
    /// What it said the first time.
    words: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    session: String,
    code_mode: bool,
}

impl CodeMode {
    /// On as `is_on` says, else as the account's option does.
    pub(in crate::crew) fn of(is_on: Option<bool>, is_option: bool) -> Self {
        Self {
            is_on: is_on.unwrap_or(is_option),
            is_option,
            is_second: is_on.is_some(),
        }
    }

    /// The session's own variable, which wins over the account's option; none where that says
    /// the same.
    pub(in crate::crew) fn env(self) -> Vec<(String, String)> {
        if self.is_on == self.is_option {
            return Vec::new();
        }
        let value = if self.is_on { "1" } else { "0" };
        vec![(VARIABLE.to_owned(), value.to_owned())]
    }
}

/// Whether the account's own conversations start in Code Mode.
pub(in crate::crew) async fn has_option(daemon: &Daemon, account: InstanceId) -> bool {
    crate::resolve::instance(daemon, &account.to_string())
        .await
        .is_ok_and(|instance| instance.claude_options.iter().any(|id| id == OPTION))
}

/// Whether a `claude` that ended said that Code Mode keeps it from resuming the conversation.
/// The words come off a terminal's rows, which may break them anywhere.
pub(in crate::crew) fn is_refusal(words: &str) -> bool {
    let words: String = words.split_whitespace().collect();
    words.contains("startedinCodeMode") && words.contains("beresumed")
}

fn read(folder: &std::path::Path, goal: &str, session: &str) -> Option<bool> {
    let bytes = files::read(folder, goal, Kind::Started, MAX_BYTES)?;
    let started: Started = serde_json::from_slice(&bytes).ok()?;
    (started.session == session).then_some(started.code_mode)
}

impl Leads {
    /// How `account` is to start `session` for `slot`'s goal.
    pub(super) async fn code_mode(
        &self,
        daemon: &Daemon,
        slot: &Slot,
        account: InstanceId,
        session: &str,
    ) -> CodeMode {
        let is_option = has_option(daemon, account).await;
        let second = lock(&slot.second)
            .as_ref()
            .filter(|second| second.account == account)
            .map(|second| second.is_on);
        if let Some(is_on) = second {
            return CodeMode {
                is_on,
                is_option,
                is_second: true,
            };
        }
        let (folder, goal) = (self.folder.clone(), slot.goal.clone());
        let session = session.to_owned();
        let kept = tokio::task::spawn_blocking(move || read(&folder, &goal, &session))
            .await
            .ok()
            .flatten();
        CodeMode {
            is_on: kept.unwrap_or(is_option),
            is_option,
            is_second: false,
        }
    }

    /// `session` got going as `code_mode` says.
    pub(super) async fn keep_code_mode(&self, goal: &str, session: &str, is_on: bool) {
        let (folder, goal) = (self.folder.clone(), goal.to_owned());
        let started = Started {
            session: session.to_owned(),
            code_mode: is_on,
        };
        let _ = tokio::task::spawn_blocking(move || {
            if read(&folder, &goal, &started.session) == Some(started.code_mode) {
                return;
            }
            let kept = serde_json::to_vec(&started)
                .map_err(std::io::Error::other)
                .and_then(|bytes| files::keep(&folder, &goal, Kind::Started, &bytes));
            if let Err(error) = kept {
                tracing::warn!(goal, kind = ?error.kind(), "could not keep what a goal's conversation was started with");
            }
        })
        .await;
    }
}

/// What to do after a start that Code Mode kept from getting going.
pub(super) enum Refused {
    /// Once more, the other way round.
    Again,
    /// Neither way: the program's own words, as far as it said any.
    Over(String),
}

/// `account`'s Claude Code refused with `words`, or asks whether to turn Code Mode on (`None`).
pub(super) fn refused(
    slot: &Slot,
    account: InstanceId,
    account_name: &str,
    tried: CodeMode,
    words: Option<String>,
) -> Refused {
    let mut second = lock(&slot.second);
    if tried.is_second {
        let first = second.take().and_then(|second| second.words);
        return Refused::Over(words.or(first).unwrap_or_else(|| {
            format!(
                "{account_name}'s Claude Code asks whether to turn on Code Mode; answer it once in \
                 a conversation of that account"
            )
        }));
    }
    *second = Some(Second {
        account,
        is_on: !tried.is_on,
        words,
    });
    Refused::Again
}

/// Why a run could not get going, if Code Mode is why: the program's words, or none when it asks.
pub(super) fn keeps(stuck: Option<ClaudeStuck>, words: Option<&str>) -> Option<Option<String>> {
    if stuck == Some(ClaudeStuck::CodeMode) {
        return Some(None);
    }
    words
        .filter(|words| is_refusal(words))
        .map(|words| Some(words.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_claude_codes_own_words_wherever_its_rows_break() {
        for words in [
            "This session was started in Code Mode (experimental), which is off, so it can't be resumed.",
            "This session was started in Code Mode (experimental), but CLAUDE_CODE_EXPERIMENTAL_CODE_MODE in your shell turns Code Mode off, so it can't be resumed.",
            "This session was started in Code M\node (experimental), which you chose not to turn on, so it can't be re\nsumed.",
        ] {
            assert!(is_refusal(words), "{words}");
        }
        for words in [
            "No conversation found with session ID: 11111111-1111-4111-8111-111111111111",
            "Code Mode is on, but this session isn't using it, so it continues with the ordinary tools.",
            "You've hit your limit",
        ] {
            assert!(!is_refusal(words), "{words}");
        }
    }

    #[test]
    fn the_variable_is_set_only_where_the_accounts_option_says_otherwise() {
        let env = |is_on, is_option| {
            CodeMode {
                is_on,
                is_option,
                is_second: false,
            }
            .env()
        };
        assert!(env(true, true).is_empty() && env(false, false).is_empty());
        assert_eq!(env(true, false), [(VARIABLE.to_owned(), "1".to_owned())]);
        assert_eq!(env(false, true), [(VARIABLE.to_owned(), "0".to_owned())]);
    }
}
