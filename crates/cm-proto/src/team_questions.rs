//! Typed questions: a worker missing material or a decision asks (the `ask` tool of its
//! `task` server) instead of guessing. Its task waits in `waiting_answer` with its slot free
//! until the person (`team.answer`) or the main account (its `answer` tool) answers; the
//! answer goes to the same worker conversation. See `docs/delegation.md`〈工單〉.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use crate::team_live::TeamSpeaker;

/// Longest question, in bytes.
pub const MAX_QUESTION_BYTES: usize = 4 * 1024;
/// Longest evidence a question carries, in bytes.
pub const MAX_EVIDENCE_BYTES: usize = 8 * 1024;
/// Longest answer, in bytes.
pub const MAX_ANSWER_BYTES: usize = 16 * 1024;
/// Options a question offers, when it offers any.
pub const MIN_QUESTION_OPTIONS: usize = 2;
pub const MAX_QUESTION_OPTIONS: usize = 6;
/// Longest option, in characters.
pub const MAX_OPTION_CHARS: usize = 200;

/// Who a question is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamQuestionTo {
    /// The person, in the app; the main account's conversation is not woken for it.
    Owner,
    /// The main account's conversation that handed the task out.
    Main,
}

/// What a question is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum TeamQuestionKind {
    /// Something the worker needs and cannot find: a file, a key, an account, a spec.
    Material,
    /// A choice that is not the worker's to make.
    Decision,
    /// A look at something before it goes on.
    Review,
}

/// A question a worker asked; open while its task is `waiting_answer`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamQuestion {
    /// Unique among the task's questions, such as `qk2m7x`.
    pub id: String,
    pub to: TeamQuestionTo,
    pub kind: TeamQuestionKind,
    pub question: String,
    /// The answers it suggests, 2 to 6; any other text answers too.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    #[cfg_attr(feature = "ts", ts(optional, as = "Option<Vec<String>>"))]
    pub options: Vec<String>,
    /// What the worker found that led to the question.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "ts", ts(optional))]
    pub evidence: Option<String>,
    pub asked_at: Timestamp,
}

/// The answer to a question, in the task's history.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct TeamAnswer {
    /// The question's id.
    pub question: String,
    /// The person (`user`) or the main account's Claude (`leader`).
    pub by: TeamSpeaker,
    pub text: String,
    pub at: Timestamp,
}

/// Parameters of `team.answer`: answers the task's open question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnswerTeamQuestion {
    pub job: String,
    /// The question's id, so that an answer never reaches a later question.
    pub question: String,
    /// At most [`MAX_ANSWER_BYTES`]; a chosen option is sent as its text.
    pub answer: String,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn questions_read_as_the_app_and_the_tools_write_them() {
        let question = TeamQuestion {
            id: "qk2m7x".into(),
            to: TeamQuestionTo::Owner,
            kind: TeamQuestionKind::Decision,
            question: "Which API version?".into(),
            options: vec!["v1".into(), "v2".into()],
            evidence: None,
            asked_at: Timestamp::UNIX_EPOCH,
        };
        assert_eq!(
            serde_json::to_value(&question).unwrap(),
            json!({"id": "qk2m7x", "to": "owner", "kind": "decision", "question": "Which API version?",
                "options": ["v1", "v2"], "askedAt": "1970-01-01T00:00:00Z"})
        );
        let entry = crate::TeamHistoryEntry::Question {
            question: question.clone(),
        };
        let stored = serde_json::to_string(&entry).unwrap();
        assert_eq!(
            serde_json::from_str::<crate::TeamHistoryEntry>(&stored).unwrap(),
            entry,
            "a history entry keeps the question's own kind: {stored}"
        );
        let answer: AnswerTeamQuestion =
            serde_json::from_value(json!({"job": "T-0001", "question": "qk2m7x", "answer": "v2"}))
                .unwrap();
        assert_eq!(answer.answer, "v2");
        assert!(
            serde_json::from_value::<AnswerTeamQuestion>(
                json!({"job": "t1", "question": "q", "answer": "a", "extra": 1})
            )
            .is_err()
        );
    }
}
