//! Cards: what `agy` waits on the person for. The first answer is the one it gets, wherever that
//! was given; whoever answers after it hears so, with the card as it now stands. What the person
//! allowed for the rest of the conversation, or by the mode, is answered without a card.

use cm_chat_proto::desktop::DesktopCardInput;
use cm_chat_proto::limits::{bound_tool_input, encoded_len};
use cm_chat_proto::{
    Capability, Card, CardAnswer, CardState, ChatCommandResult, ItemBody, PermissionDecision,
    ViewerKind, ViewerRef,
};
use serde_json::Value;

use super::AgyConversation;
use super::asking::Questions;
use crate::agy::approval::{self, Approval, Asker};
use crate::agy::call::Call;
use crate::agy::ours;
use crate::agy::rows::full_name;
use crate::agy::sessions;
use crate::conversation::memory::value_bytes;
use crate::conversation::queue::Entry;
use crate::conversation::{CommandOutcome, CommandRefused, OwnCard};
use crate::translate::card_item_id;

/// After a card's id: what this app says on it, by codes, for the desktop. The card itself says
/// the same to a phone.
const WORDS: &str = "/words";

/// A request that waits for the person, by the row of its card.
#[derive(Debug)]
struct Waiting {
    card: String,
    /// `agy`'s id for the request.
    request: Value,
    params: Value,
    call: Call,
    approval: Approval,
}

#[derive(Debug, Default)]
pub(super) struct Cards {
    waiting: Vec<Waiting>,
    pub(super) questions: Questions,
    /// The messages that say why the person said no, by their ids, in that order.
    reasons: Vec<String>,
}

impl Cards {
    pub(super) fn is_waiting(&self) -> bool {
        !self.waiting.is_empty() || self.questions.is_waiting()
    }

    pub(super) fn bytes(&self) -> usize {
        let of = |waiting: &Waiting| {
            waiting.card.len()
                + value_bytes(&waiting.params)
                + waiting.call.bytes()
                + value_bytes(&waiting.approval.input)
                + 256
        };
        self.waiting.iter().map(of).sum::<usize>() + self.questions.bytes()
    }
}

impl AgyConversation {
    pub(super) fn on_permission(&mut self, id: &Value, params: &Value) {
        let told = params.get("toolCall").unwrap_or(&Value::Null);
        self.on_call(told, false);
        self.does_something();
        let is_over = self.stopping.is_some() || !self.turn.is_running();
        let Some(call) = Call::new(told, self.now).filter(|_| !is_over) else {
            self.send_line(ours::answer(id, approval::cancelled()));
            return;
        };
        let agent = self.subagents.name_of(&call);
        let tool = full_name(&call, &self.setup.names);
        let is_allowed = self.controls.asks_nobody() || self.allowed.has(&call, &tool);
        if (is_allowed || sessions::asks_by_itself(&call, &self.setup.names))
            && let Some(answer) = approval::answer(params, PermissionDecision::Allow)
        {
            self.send_line(ours::answer(id, answer));
            return;
        }
        let asker = Asker {
            servers: &self.setup.names,
            cwd: &self.setup.cwd,
            agent: agent.as_deref(),
        };
        let approval = Approval::of(&call, asker);
        let card = self.next_card_id(id);
        let body = ItemBody::Card(Box::new(Card {
            ask: approval.ask.clone(),
            state: CardState::Pending,
            words: approval.words.clone(),
        }));
        self.cards.waiting.push(Waiting {
            card: card.clone(),
            request: id.clone(),
            params: params.clone(),
            call,
            approval,
        });
        self.desktop.revision += 1;
        self.add_row(card, body, None);
    }

    /// The row of a card for `agy`'s request `id`.
    pub(super) fn next_card_id(&self, id: &Value) -> String {
        let number = id.as_str().map_or_else(|| id.to_string(), str::to_owned);
        let number: String = number
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect();
        let said = self.turn.said().unwrap_or_default();
        self.free_id(&card_item_id(&format!("{said}-{number}")))
    }

    /// Nothing that was asked waits any more; what `agy` is told of what did.
    pub(super) fn cancel_cards(&mut self) -> Vec<Value> {
        let gone = std::mem::take(&mut self.cards.waiting);
        for waiting in &gone {
            self.settle_card(&waiting.card, CardState::Cancelled);
        }
        let gone = gone.iter();
        let mut lines: Vec<Value> = gone
            .map(|waiting| ours::answer(&waiting.request, approval::cancelled()))
            .collect();
        lines.extend(self.cancel_questions());
        lines
    }

    /// The call `id` is over, and nobody was heard on it: the model ended the subagent that asked.
    pub(super) fn withdraw_card_of(&mut self, id: &str) {
        let mut waiting = self.cards.waiting.iter();
        if let Some(at) = waiting.position(|waiting| waiting.call.id == id) {
            let gone = self.cards.waiting.remove(at);
            self.settle_card(&gone.card, CardState::Cancelled);
            self.send_line(ours::answer(&gone.request, approval::cancelled()));
        }
    }

    /// The conversation is over: also the daemon's own.
    pub(super) fn fail_open_cards(&mut self) {
        let waiting = self.items.iter().filter(|entry| entry.is_waiting_card());
        let waiting: Vec<String> = waiting.map(|entry| entry.item.id.clone()).collect();
        for card in waiting {
            self.settle_card(&card, CardState::Cancelled);
        }
    }

    pub(super) fn settle_card(&mut self, id: &str, state: CardState) {
        self.desktop.revision += 1;
        self.change_item(id, |entry| {
            if let ItemBody::Card(card) = &mut entry.item.body {
                card.state = state;
            }
        });
    }

    pub(super) fn answer_card(
        &mut self,
        key: &str,
        viewer: &ViewerRef,
        kind: ViewerKind,
        granted: &[Capability],
        card: &str,
        answer: CardAnswer,
    ) -> CommandOutcome {
        let entry = self.items.get(card).ok_or(CommandRefused::NoCard)?;
        let ItemBody::Card(current) = &entry.item.body else {
            return Err(CommandRefused::NoCard);
        };
        if current.state != CardState::Pending {
            return Ok(ChatCommandResult::AlreadyAnswered {
                item: entry.item.clone(),
            });
        }
        if kind != ViewerKind::Desktop && !current.ask.is_answerable_by(granted) {
            return Err(CommandRefused::DesktopOnly);
        }
        if self.plans.is_asked_in(card) {
            return self.answer_plan(key, viewer, kind, answer);
        }
        if self.cards.questions.is_open(card) {
            return self.answer_question(viewer, kind, card, answer);
        }
        let mut waiting = self.cards.waiting.iter();
        let at = waiting.position(|waiting| waiting.card == card);
        let at = at.ok_or(CommandRefused::NoCard)?;
        let CardAnswer::Permission { decision, note, .. } = &answer else {
            return Err(CommandRefused::AnswerMismatch);
        };
        let (decision, note) = (*decision, note.clone().unwrap_or_default());
        let waiting = &self.cards.waiting[at];
        if decision == PermissionDecision::AllowSession && waiting.approval.grant.is_none() {
            return Err(CommandRefused::AnswerMismatch);
        }
        let result = approval::answer(&waiting.params, decision);
        let result = result.ok_or(CommandRefused::AnswerMismatch)?;
        let waiting = self.cards.waiting.remove(at);
        let is_subagents = waiting.call.subagent().is_some();
        self.send_line(ours::answer(&waiting.request, result));
        let state = CardState::Answered {
            answer: answer.clone(),
            by: kind,
            at: self.now,
            viewer: Some(viewer.clone()),
            label: None,
        };
        self.settle_card(card, state.clone());
        match decision {
            PermissionDecision::AllowSession => {
                if let Some(grant) = waiting.approval.grant {
                    self.allowed.add(grant);
                    self.answer_the_like(&state);
                }
            }
            PermissionDecision::Deny => {
                if is_subagents {
                    // The others go on, and so does the conversation's own turn with them.
                    self.subagents.is_refused(&waiting.call, self.now);
                    self.desktop.revision += 1;
                } else {
                    self.call_denied(&waiting.call.id);
                    self.turn.note_denied(!note.trim().is_empty());
                }
                self.tell_why(key, note.trim());
            }
            _ => {}
        }
        if decision != PermissionDecision::Deny && is_subagents {
            self.subagents.goes_on(self.now);
        }
        Ok(ChatCommandResult::Done)
    }

    /// Other cards ask for what was just allowed for the whole conversation.
    fn answer_the_like(&mut self, state: &CardState) {
        let names = &self.setup.names;
        let allowed = &self.allowed;
        let is_alike =
            |waiting: &Waiting| allowed.has(&waiting.call, &full_name(&waiting.call, names));
        let (alike, others) = std::mem::take(&mut self.cards.waiting)
            .into_iter()
            .partition(is_alike);
        self.cards.waiting = others;
        let alike: Vec<Waiting> = alike;
        for waiting in alike {
            let answer = approval::answer(&waiting.params, PermissionDecision::Allow);
            let answer = answer.unwrap_or_else(approval::cancelled);
            self.send_line(ours::answer(&waiting.request, answer));
            self.settle_card(&waiting.card, state.clone());
            if waiting.call.subagent().is_some() {
                self.subagents.goes_on(self.now);
            }
        }
    }

    /// The person said no: `agy` ends the turn, and the model never hears why. What they said
    /// goes as their next message, ahead of what waits but for what they said so before.
    fn tell_why(&mut self, key: &str, note: &str) {
        if note.is_empty() {
            return;
        }
        let entry = self.queue_entry(key, note, Vec::new());
        let reasons = &mut self.cards.reasons;
        let is_reason = |entry: &&Entry| reasons.contains(&entry.id);
        let at = self.queue.entries().iter().take_while(is_reason).count();
        if at == 0 {
            reasons.clear();
        }
        reasons.push(entry.id.clone());
        self.queue.insert(at, entry);
    }

    pub(super) fn on_own_card(&mut self, own: OwnCard) {
        if self.is_ended() {
            return;
        }
        let Some(mut entry) = own.among(&self.items) else {
            return;
        };
        let id = entry.item.id.clone();
        if self.items.contains(&id) {
            self.change_item(&id, |there| there.item.body = entry.item.body);
        } else {
            entry.item.at = self.now;
            self.add_entry(entry, false);
        }
    }

    /// What the desktop draws the waiting cards from, oldest first, within `room` bytes.
    pub(super) fn card_inputs(&self, room: usize) -> Vec<DesktopCardInput> {
        let size_of = |card: &DesktopCardInput| encoded_len(card).unwrap_or(usize::MAX);
        let mut left = room;
        let mut cards = Vec::new();
        for waiting in &self.cards.waiting {
            let approval = &waiting.approval;
            let mut card = DesktopCardInput {
                card: waiting.card.clone(),
                input: (!approval.input.is_null()).then(|| approval.input.clone()),
                can_remember: approval.grant.is_some(),
            };
            let mut size = size_of(&card);
            if size >= left {
                // Too much to give whole: the desktop draws it from the card's detail.
                card.input = None;
                size = size_of(&card);
            }
            if size >= left {
                break;
            }
            left -= size + 1;
            cards.push(card);
        }
        // Only in the room that is left: without them the card says the same in Chinese.
        for waiting in &self.cards.waiting[..cards.len()] {
            let words = waiting.approval.told();
            if words.is_null() || bound_tool_input(&words) != words {
                continue;
            }
            let card = DesktopCardInput {
                card: format!("{}{WORDS}", waiting.card),
                input: Some(words),
                can_remember: false,
            };
            let size = size_of(&card);
            if size < left {
                left -= size + 1;
                cards.push(card);
            }
        }
        cards.extend(self.items.own_words(left));
        cards
    }
}
