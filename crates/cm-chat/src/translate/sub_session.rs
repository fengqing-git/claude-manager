//! A sub-session's start card: what Claude asks for, as one line of title and its task, and what
//! came of it, which the daemon's sub-session rules say in the label of the answer they give the
//! bridge (`label.rs`), so that a conversation rebuilt from the bridge's log reads it back.

use cm_chat_proto::limits::cut_chars;
use cm_chat_proto::{CardAnswer, CardAsk, SubSessionRefusal};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A sub-session's title, in characters.
pub const MAX_SUB_SESSION_TITLE_CHARS: usize = 80;
/// A sub-session's task or background, in characters.
pub const MAX_SUB_SESSION_TASK_CHARS: usize = 20_000;

/// One line: control characters become spaces, and what the CLI's box acts on goes from its
/// start (a slash command, `!`, `#`, `@`). `None` when nothing is left.
pub fn title_line(value: &str) -> Option<String> {
    let flat: String = value
        .chars()
        .map(|char| {
            if char.is_control() || matches!(char, '\u{2028}' | '\u{2029}') {
                ' '
            } else {
                char
            }
        })
        .collect();
    let joined = flat.split_whitespace().collect::<Vec<_>>().join(" ");
    let plain = joined.trim_start_matches(|char: char| {
        char.is_whitespace() || matches!(char, '/' | '!' | '#' | '@')
    });
    let line = cut_chars(plain, MAX_SUB_SESSION_TITLE_CHARS).trim();
    (!line.is_empty()).then(|| line.to_owned())
}

/// The card for a start request's input, whatever it holds: the rules refuse what is out of
/// bounds, and the card still says what was asked.
pub fn sub_session_ask(input: Option<&Value>) -> CardAsk {
    let text = |key: &str| {
        input
            .and_then(|input| input.get(key))
            .and_then(Value::as_str)
    };
    CardAsk::SubSession {
        title: text("title").and_then(title_line).unwrap_or_default(),
        prompt: text("prompt")
            .map(|prompt| cut_chars(prompt, MAX_SUB_SESSION_TASK_CHARS).to_owned())
            .unwrap_or_default(),
        folder: text("folder").map(str::to_owned),
        is_worktree: input
            .and_then(|input| input.get("worktree"))
            .and_then(Value::as_bool)
            .unwrap_or(false),
        session: None,
        refusal: None,
        limit: None,
    }
}

/// What came of a start card, as the rules answered it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind", rename = "subSession")]
pub struct SubSessionOutcome {
    pub is_started: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refusal: Option<SubSessionRefusal>,
    /// The cap's number, for a refusal that has one on the card (`chatLimit`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<u32>,
}

impl SubSessionOutcome {
    /// The label the rules answer the bridge with: the answer in the contract's JSON, with what
    /// came of it besides.
    pub fn label(&self) -> Option<String> {
        serde_json::to_string(self).ok()
    }

    /// The outcome a label of the rules' holds.
    pub fn of_label(label: &str) -> Option<Self> {
        serde_json::from_str(label).ok()
    }

    pub fn answer(&self) -> CardAnswer {
        CardAnswer::SubSession {
            is_started: self.is_started,
        }
    }

    /// Writes what came of it into the card's ask.
    pub fn apply(&self, ask: &mut CardAsk) {
        if let CardAsk::SubSession {
            session,
            refusal,
            limit,
            ..
        } = ask
        {
            session.clone_from(&self.session);
            *refusal = self.refusal;
            *limit = self.limit;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_title_is_one_line_the_box_would_never_act_on() {
        assert_eq!(
            title_line("  /fix\tthe\nlogin  ").as_deref(),
            Some("fix the login")
        );
        assert_eq!(title_line("!#@ go").as_deref(), Some("go"));
        assert_eq!(title_line("/ \n "), None);
        assert_eq!(
            title_line(&"x".repeat(200)).map(|title| title.chars().count()),
            Some(MAX_SUB_SESSION_TITLE_CHARS)
        );
    }

    #[test]
    fn the_card_says_what_was_asked() {
        let input = json!({"title": "Fix CI", "prompt": "Make it green", "folder": "/work/app",
            "worktree": true, "context": "ctx", "isAsked": true});
        assert_eq!(
            sub_session_ask(Some(&input)),
            CardAsk::SubSession {
                title: "Fix CI".to_owned(),
                prompt: "Make it green".to_owned(),
                folder: Some("/work/app".to_owned()),
                is_worktree: true,
                session: None,
                refusal: None,
                limit: None,
            }
        );
    }

    #[test]
    fn an_outcome_reads_back_from_its_label_as_an_answer_too() {
        let outcome = SubSessionOutcome {
            is_started: false,
            session: None,
            refusal: Some(SubSessionRefusal::Limit),
            limit: None,
        };
        let label = outcome.label().expect("a label");
        assert_eq!(SubSessionOutcome::of_label(&label), Some(outcome));
        assert_eq!(
            serde_json::from_str::<CardAnswer>(&label).ok(),
            Some(CardAnswer::SubSession { is_started: false })
        );
    }

    #[test]
    fn a_refusal_for_the_kept_conversations_carries_their_number_to_the_card() {
        let outcome = SubSessionOutcome {
            is_started: false,
            session: None,
            refusal: Some(SubSessionRefusal::ChatLimit),
            limit: Some(32),
        };
        let label = outcome.label().expect("a label");
        assert_eq!(
            label,
            r#"{"kind":"subSession","isStarted":false,"refusal":"chatLimit","limit":32}"#
        );
        let mut ask = sub_session_ask(Some(&json!({"title": "Fix CI", "prompt": "Go"})));
        SubSessionOutcome::of_label(&label)
            .expect("an outcome")
            .apply(&mut ask);
        assert!(
            matches!(
                ask,
                CardAsk::SubSession {
                    refusal: Some(SubSessionRefusal::ChatLimit),
                    limit: Some(32),
                    ..
                }
            ),
            "{ask:?}"
        );
        // An older daemon's label reads as before: no number.
        let older = r#"{"kind":"subSession","isStarted":false,"refusal":"folder"}"#;
        assert_eq!(
            SubSessionOutcome::of_label(older),
            Some(SubSessionOutcome {
                is_started: false,
                session: None,
                refusal: Some(SubSessionRefusal::Folder),
                limit: None,
            })
        );
    }
}
