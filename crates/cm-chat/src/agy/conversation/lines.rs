//! What the program says: answers to what it was asked, what it asks itself, and what happens in
//! the conversation.

use serde_json::Value;

use super::AgyConversation;
use crate::agy::attempts::Count;
use crate::agy::wire::{self, Message, Update, Usage};
use crate::agy::{ours, questions, slash};

impl AgyConversation {
    pub(super) fn on_line(&mut self, line: u64, value: &Value) {
        if self.is_ended() || line <= self.link.last_line {
            return;
        }
        self.link.last_line = line;
        match wire::read(value) {
            Some(Message::Answer(id, outcome)) => self.on_answer(id, outcome),
            Some(Message::Request { id, method, params }) => self.on_request(id, method, params),
            Some(Message::Update { session, update }) if session == self.link.session => {
                let is_of_the_past = matches!(
                    update,
                    Update::Asked(_)
                        | Update::Said { .. }
                        | Update::Call(_)
                        | Update::CallChanged(_)
                );
                match &mut self.link.reading {
                    Some(reader) if is_of_the_past => reader.take(update),
                    _ => self.on_update(update),
                }
            }
            Some(Message::Update { .. }) | None => {}
        }
    }

    fn on_request(&mut self, id: &Value, method: &str, params: &Value) {
        match method {
            "session/request_permission" => self.on_permission(id, params),
            questions::METHOD => self.on_question(id, params),
            _ => self.send_line(ours::unknown_method(id)),
        }
    }

    fn on_update(&mut self, update: Update<'_>) {
        self.is_heard_of();
        match update {
            // Said again once in a while after a stop: whoever sent it has it already.
            Update::Asked(_) => {}
            Update::Said { kind, step, text } => self.on_said(kind, step, text),
            Update::Call(told) => self.on_call(told, true),
            Update::CallChanged(told) => self.on_call(told, false),
            Update::Usage(usage) => self.on_usage(usage),
            Update::Title(title) => self.out.titled = Some(title.to_owned()),
            Update::Mode(_) | Update::Options(_) => self.controls.on_update(update),
            Update::Commands(told) => {
                self.desktop.commands = slash::offered(told);
                self.desktop.revision += 1;
            }
        }
    }

    pub(super) fn on_usage(&mut self, usage: Usage) {
        self.desktop.used = Some((usage.used, usage.size));
        self.desktop.revision += 1;
        self.count_is_of_next();
        if self.is_unread_yet() || !self.turn.is_running() {
            // Of what the model may be about to say by itself.
            self.early_count = Some((usage, self.now));
            return;
        }
        let Some(tokens) = usage.turn else {
            let is_unasked = self.is_unasked() && usage.used > 0;
            if let Some(running) = self.turn.running_mut().filter(|_| is_unasked) {
                running.attempts.counted_somehow();
            }
            return;
        };
        // The service answered: what looked like an error was the model's own words.
        self.held_is_over();
        // Also where nothing is in the answer: it was asked with the message.
        self.note_heard();
        let Some(running) = self.turn.running_mut() else {
            return;
        };
        running.tokens = Some(tokens);
        let count = running.attempts.counted(tokens.input + tokens.cache_read);
        let has_counted = running.attempts.has_counted_words();
        if count == Count::Attempt {
            running.former.clear();
        }
        self.turn.counts_come |= has_counted;
        match count {
            Count::Fine | Count::Attempt => {}
            Count::Another => self.part_from_former(),
            Count::TooMany => self.give_up(),
        }
    }
}
