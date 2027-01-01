//! The model's questions: what it asks waits as a card, or as one after the other where there are
//! more than fit on one, until the person answers, the turn is stopped or the program is gone.

use std::collections::BTreeMap;

use cm_chat_proto::{
    Card, CardAnswer, CardAsk, CardState, ChatCommandResult, ItemBody, ViewerKind, ViewerRef,
};
use serde_json::Value;

use super::AgyConversation;
use crate::agy::questions::{Form, Next};
use crate::agy::{ours, questions};
use crate::conversation::memory::value_bytes;
use crate::conversation::{CommandOutcome, CommandRefused};

#[derive(Debug)]
struct Asked {
    /// The card that asks what comes next of the form.
    card: String,
    /// `agy`'s id for the request.
    request: Value,
    form: Form,
}

#[derive(Debug, Default)]
pub(super) struct Questions {
    waiting: Vec<Asked>,
}

impl Questions {
    pub(super) fn is_waiting(&self) -> bool {
        !self.waiting.is_empty()
    }

    fn place_of(&self, card: &str) -> Option<usize> {
        self.waiting.iter().position(|asked| asked.card == card)
    }

    pub(super) fn is_open(&self, card: &str) -> bool {
        self.place_of(card).is_some()
    }

    pub(super) fn bytes(&self) -> usize {
        let of =
            |asked: &Asked| asked.card.len() + value_bytes(&asked.request) + asked.form.bytes();
        self.waiting.iter().map(of).sum()
    }
}

impl AgyConversation {
    pub(super) fn on_question(&mut self, id: &Value, params: &Value) {
        self.does_something();
        if self.stopping.is_some() || !self.turn.is_running() {
            self.send_line(ours::answer(id, questions::cancelled()));
            return;
        }
        let Some(form) = Form::read(params) else {
            self.send_line(ours::answer(id, questions::declined()));
            self.add_told_notice(
                questions::DECLINED,
                BTreeMap::new(),
                Some(questions::DECLINED_WORDS.to_owned()),
            );
            return;
        };
        let card = self.show_questions(id, form.ask());
        self.cards.questions.waiting.push(Asked {
            card,
            request: id.clone(),
            form,
        });
    }

    fn show_questions(&mut self, request: &Value, ask: CardAsk) -> String {
        let card = self.next_card_id(request);
        let body = ItemBody::Card(Box::new(Card {
            ask,
            state: CardState::Pending,
            words: Vec::new(),
        }));
        self.desktop.revision += 1;
        self.add_row(card.clone(), body, None);
        card
    }

    /// What was answered on `card` goes once nothing more is to be asked.
    pub(super) fn answer_question(
        &mut self,
        viewer: &ViewerRef,
        kind: ViewerKind,
        card: &str,
        answer: CardAnswer,
    ) -> CommandOutcome {
        let waiting = &mut self.cards.questions;
        let at = waiting.place_of(card).ok_or(CommandRefused::NoCard)?;
        let CardAnswer::Question {
            answers,
            is_skipped,
        } = &answer
        else {
            return Err(CommandRefused::AnswerMismatch);
        };
        let asked = &mut waiting.waiting[at];
        let next = asked.form.take(answers, *is_skipped);
        let next = next.ok_or(CommandRefused::AnswerMismatch)?;
        let request = asked.request.clone();
        let state = CardState::Answered {
            answer,
            by: kind,
            at: self.now,
            viewer: Some(viewer.clone()),
            label: None,
        };
        self.settle_card(card, state);
        match next {
            Next::Card(ask) => {
                let card = self.show_questions(&request, ask);
                self.cards.questions.waiting[at].card = card;
            }
            Next::Answer(result) => {
                self.cards.questions.waiting.remove(at);
                self.send_line(ours::answer(&request, result));
            }
        }
        Ok(ChatCommandResult::Done)
    }

    /// No question waits any more; what `agy` is told of those that did.
    pub(super) fn cancel_questions(&mut self) -> Vec<Value> {
        let gone = std::mem::take(&mut self.cards.questions.waiting);
        let gone = gone.into_iter().map(|asked| {
            self.settle_card(&asked.card, CardState::Cancelled);
            ours::answer(&asked.request, questions::cancelled())
        });
        gone.collect()
    }
}
