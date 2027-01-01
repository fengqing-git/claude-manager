//! The plan the conversation came to last. Once its turn is over the row that holds the plan asks
//! the person, and their yes goes in a message, in a mode that may change files. Whatever else
//! they say next ends the card, and the plan stands there as it was said.

use cm_chat_proto::{
    CardAnswer, CardState, ChatCommandResult, ItemBody, PermissionModeId, PlanDecision,
    TurnEndReason, ViewerKind, ViewerRef,
};
use serde_json::Value;

use super::AgyConversation;
use crate::agy::plan::{self, Change, Draft};
use crate::agy::rows::item_of;
use crate::agy::slash;
use crate::conversation::items::Entry;
use crate::conversation::{CommandOutcome, CommandRefused};

#[derive(Debug, Default)]
pub(super) struct Plans {
    draft: Draft,
    /// The row of the plan that nobody said anything of yet, and whether it asks.
    open: Option<(String, bool)>,
    /// That of the one said yes to, until this went.
    approved: Option<String>,
}

impl Plans {
    /// The conversation goes on once the person said how.
    pub(super) fn is_waiting(&self) -> bool {
        self.open.is_some()
    }

    pub(super) fn is_asked_in(&self, row: &str) -> bool {
        matches!(&self.open, Some((open, true)) if open == row)
    }

    pub(super) fn bytes(&self) -> usize {
        self.draft.bytes()
    }
}

impl AgyConversation {
    /// The message `words` begins a turn: the plan before it is passed, or said yes to.
    pub(super) fn plan_goes_on(&mut self, words: &str) {
        self.plans.approved = None;
        if plan::is_yes(words)
            && let Some((row, _)) = self.plans.open.take()
        {
            // Typed, or sent by an engine before this one.
            self.show_plan(&row, plan::approved(self.now));
        }
        self.pass_plan();
        let is_typed = plan::behind_plan(words).is_some();
        let is_planned = self.controls.is_planning() && !self.begins_with_command(words);
        self.plans.draft.begin(is_typed || is_planned);
    }

    /// `agy` sets no mode before one of its own commands.
    fn begins_with_command(&self, words: &str) -> bool {
        let commands = &self.desktop.commands;
        if commands.is_empty() {
            // It did not list them yet.
            return slash::needs_own_turn(words.trim_start());
        }
        let first = words.split_whitespace().next().unwrap_or_default();
        let name = first.strip_prefix('/');
        name.is_some_and(|name| commands.iter().any(|command| command.name == name))
    }

    pub(super) fn note_plan(&mut self, told: &Value) {
        if let Some(change) = Change::read(told) {
            self.plans.draft.note(&change);
        }
    }

    /// The turn of `said` is over, and with it the plan it came to if it went through.
    pub(super) fn plan_is_ready(&mut self, said: &str, reason: TurnEndReason) {
        let words = self.plans.draft.take();
        let Some(words) = words.filter(|_| reason == TurnEndReason::Done) else {
            return;
        };
        self.pass_plan();
        let row = self.free_id(&plan::row_id(said));
        let (body, full) = plan::said(&words);
        let mut entry = Entry::new(item_of(&row, self.now, body));
        entry.full = full;
        self.add_entry(entry, false);
        self.plans.open = Some((row, false));
        self.hold_for_plan();
    }

    /// The past was read: `row` is that of the plan it ends with, if it does.
    pub(super) fn follow_plan(&mut self, row: Option<String>) {
        if self.controls.is_planning() {
            self.plans.open = row.map(|row| (row, false));
            self.hold_for_plan();
        }
    }

    /// The daemon's own messages do not go on from a plan before the person said how, unless a
    /// message of theirs does.
    pub(super) fn hold_for_plan(&mut self) {
        let mut own = self.queue.entries().iter().filter(|entry| entry.is_person);
        let goes_on = own.next().is_some_and(|entry| !entry.is_failed);
        if self.plans.is_waiting() && !goes_on {
            self.queue.hold_daemons();
        }
    }

    /// Asks the person about the plan that is ready.
    pub(super) fn ask_about_plan(&mut self) {
        let is_free = self.is_open() && !self.is_closing && !self.is_busy();
        let Some((row, false)) = self.plans.open.clone().filter(|_| is_free) else {
            return;
        };
        self.show_plan(&row, CardState::Pending);
        self.plans.open = Some((row, true));
    }

    fn show_plan(&mut self, row: &str, state: CardState) {
        self.change_item(row, |entry| {
            if let Some(card) = plan::card_of(&entry.item.body, state) {
                entry.item.body = card;
            }
        });
    }

    /// Nobody is asked about it any more: it stands as it was said.
    pub(super) fn pass_plan(&mut self) {
        self.plan_waits();
        self.plans.open = None;
    }

    /// The model does something by itself: it asks again after that.
    pub(super) fn plan_waits(&mut self) {
        let Some((row, is_asking)) = &mut self.plans.open else {
            return;
        };
        *is_asking = false;
        let row = row.clone();
        self.change_item(&row, |entry| {
            if let Some(words) = plan::words_of(&entry.item.body) {
                entry.item.body = words;
            }
        });
    }

    /// What the person says of the plan. A yes goes in the mode it names; words go as if they
    /// were typed, and the conversation goes on planning.
    pub(super) fn answer_plan(
        &mut self,
        key: &str,
        viewer: &ViewerRef,
        kind: ViewerKind,
        answer: CardAnswer,
    ) -> CommandOutcome {
        let CardAnswer::Plan { decision } = &answer else {
            return Err(CommandRefused::AnswerMismatch);
        };
        if self.is_busy() || self.stopping.is_some() {
            return Err(CommandRefused::NotReady);
        }
        match decision {
            PlanDecision::Approve { then } if plan::THEN.contains(then) => {
                self.controls.set_mode(*then)?;
                let state = CardState::Answered {
                    answer,
                    by: kind,
                    at: self.now,
                    viewer: Some(viewer.clone()),
                    label: None,
                };
                self.say_yes(key, state);
            }
            PlanDecision::KeepPlanning { note } if note.trim().is_empty() => {
                self.pass_plan();
                self.queue.release_held();
            }
            PlanDecision::KeepPlanning { note } => {
                let note = note.trim().to_owned();
                self.controls.set_mode(PermissionModeId::Plan)?;
                self.send_words(key, &note)?;
                self.pass_plan();
            }
            PlanDecision::Approve { .. } | PlanDecision::Unknown => {
                return Err(CommandRefused::AnswerMismatch);
            }
        }
        Ok(ChatCommandResult::Done)
    }

    /// It goes before anything else that waits, once `agy` was told the mode.
    fn say_yes(&mut self, key: &str, state: CardState) {
        if let Some((row, _)) = self.plans.open.take() {
            self.show_plan(&row, state);
            self.plans.approved = Some(row);
        }
        let entry = self.queue_entry(key, plan::YES, Vec::new());
        self.queue.release_held();
        self.queue.put_back(vec![entry], false);
    }

    /// `agy` would not be set to the mode of a yes, which waits for that.
    pub(super) fn yes_came_back(&mut self) {
        let head = self.queue.entries().first();
        let head = head.filter(|entry| plan::is_yes(&entry.text) && self.plans.approved.is_some());
        if let Some(id) = head.map(|entry| entry.id.clone()) {
            self.queue.remove(&id);
            self.yes_is_off();
        }
    }

    /// A yes was taken out of the queue: the plan asks again.
    pub(super) fn yes_is_off(&mut self) {
        if let Some(row) = self.plans.approved.take() {
            self.plans.open = Some((row, false));
            self.hold_for_plan();
        }
    }

    /// Whether `body` is of a message that begins a turn.
    pub(super) fn is_message(body: &ItemBody) -> bool {
        matches!(body, ItemBody::User { .. }) || plan::is_go_ahead(body)
    }
}
