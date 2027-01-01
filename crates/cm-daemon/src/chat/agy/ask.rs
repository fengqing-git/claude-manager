//! The service's questions (`chat.ask`) about a conversation with Antigravity. The keeper answers
//! those about files, notes and worktrees, as Claude's bridge does; nobody answers the rest.

use cm_chat::wire::{BridgeCommand, parse_line};
use serde_json::Value;

use super::runner::AgyRunner;
use crate::chat::handle::{Answers, AskRefused, Question};
use crate::chat::runner::questions::Questions;

/// A question on its way.
struct Put {
    /// To write, with its newline.
    line: String,
    /// Where the answers come.
    answers: Answers,
    /// The conversation's tab closes with it: it is for the keeper to see to once nothing of the
    /// conversation runs any more.
    is_last: bool,
}

pub(super) struct Asking {
    /// Starts every id.
    prefix: String,
    next: u64,
    questions: Questions,
}

impl Asking {
    pub(super) fn new(prefix: &str) -> Self {
        Self {
            prefix: prefix.to_owned(),
            next: 0,
            questions: Questions::default(),
        }
    }

    fn ask(&mut self, question: Question) -> Result<Put, AskRefused> {
        if self.questions.is_full() {
            return Err(AskRefused::Busy);
        }
        let id = format!("{}-{}", self.prefix, self.next);
        self.next += 1;
        let command = question(id.clone());
        let is_last = match &command {
            BridgeCommand::ListFiles { .. }
            | BridgeCommand::NotesFolder { .. }
            | BridgeCommand::NotesMember { .. }
            | BridgeCommand::RepoInfo { .. }
            | BridgeCommand::ListWorktrees { .. }
            | BridgeCommand::WorktreeStatus { .. }
            | BridgeCommand::WorktreeIgnore { .. } => false,
            BridgeCommand::WorktreeRemove { wait, .. }
            | BridgeCommand::WorktreeRelease { wait, .. } => *wait,
            _ => return Err(AskRefused::Unsupported),
        };
        Ok(Put {
            line: command.encode().map_err(|_| AskRefused::Unsupported)?,
            answers: self.questions.listen(id, &command),
            is_last,
        })
    }

    /// Whoever still waits for an answer hears that none comes.
    pub(super) fn nobody_answers(&mut self) {
        self.questions = Questions::default();
    }

    /// Hands on what answers a question.
    pub(super) fn hear(&mut self, answer: &Value) {
        if let Ok(message) = parse_line(&answer.to_string()) {
            self.questions.route(&message);
        }
    }
}

impl AgyRunner {
    pub(super) async fn ask(&mut self, question: Question) -> Result<Answers, AskRefused> {
        let is_there = self.is_linked || self.link.is_joined();
        if !is_there || self.is_closing || self.conversation.is_ended() {
            return Err(AskRefused::NotRunning);
        }
        let Put {
            line,
            answers,
            is_last,
        } = self.asking.ask(question)?;
        if is_last {
            self.last_words.get_or_insert_default().push(line);
            self.begin_closing().await;
        } else if self.link.is_joined() {
            self.link.write(line.into());
        } else {
            self.unasked.push(line);
            let rests = !self.link.is_wanted() && !self.link.is_ending();
            if rests && !self.link.has_way() && self.opening.is_none() && self.open_at.is_none() {
                self.open_to_ask();
            }
        }
        Ok(answers)
    }
}
