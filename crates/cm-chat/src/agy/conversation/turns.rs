//! Turns: what a message begins, and its end with what it changed and took. `agy` says no word of
//! a turn's beginning; its end is the answer to the last message that is in it. What comes after
//! that belongs to it still, and begins none.

use std::collections::BTreeMap;

use cm_chat_proto::{
    FileChange, ItemBody, Timestamp, ToolCall, ToolState, TurnEndReason, TurnTokens, notice,
};
use serde_json::Value;

use super::AgyConversation;
use super::send::{Sent, refer};
use super::stop::Why;
use super::streams::Former;
use super::timers::Purpose;
use crate::agy::attempts::Attempts;
use crate::agy::failure::{Failure, is_marked};
use crate::agy::kept::{AgyCut, AgyNotice, AgySaid, AgyTurnKept};
use crate::agy::wire::{step_name, step_number, text, tokens};
use crate::agy::{AgyNews, AgyRequest, BEGINNING};
use crate::conversation::turn::{millis_between, note_change};
use crate::conversation::{BlockKind, PersonMessages};

/// The person said no: the model says nothing more by itself.
const STOPPED_BY_DENIAL: &str = notice::TURN_STOPPED_BY_DENIAL;
const DENIAL_WORDS: &str = "你没有允许，这一轮就停在这里了。要它继续，再说一句就好。";
const END: &str = "end-";
const NOTICE: &str = "notice-";

/// Words that may be an error.
#[derive(Debug)]
pub(super) struct Held {
    pub(super) step: Option<String>,
    pub(super) text: String,
    since: Timestamp,
    /// The message they are of was answered since, and another one waits behind it.
    is_answered: bool,
}

impl Held {
    pub(super) fn new(step: Option<&str>, words: &str, since: Timestamp) -> Self {
        Self {
            step: step.map(str::to_owned),
            text: words.to_owned(),
            since,
            is_answered: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) enum How {
    Done,
    Stopped,
    /// The program was gone before the turn was over.
    BrokenOff,
    /// By the person's no.
    Denied,
    Failed(Failure),
}

impl How {
    fn reason(&self) -> TurnEndReason {
        match self {
            How::Done => TurnEndReason::Done,
            How::Stopped | How::BrokenOff | How::Denied => TurnEndReason::Stopped,
            How::Failed(_) => TurnEndReason::Error,
        }
    }
}

/// The answer to a message whose turn was stopped.
pub(super) const CANCELLED: &str = "cancelled";

#[derive(Debug)]
pub(super) struct Running {
    /// The message that began it.
    pub(super) kept: AgySaid,
    started_at: Timestamp,
    pub(super) attempts: Attempts,
    /// It came to nothing too often: what is said until it stops is not shown.
    pub(super) is_given_up: bool,
    /// `agy` answered its last message, with whatever came of that.
    is_answered: bool,
    pub(super) held: Option<Held>,
    /// What it took under the messages answered already.
    before: Option<TurnTokens>,
    pub(super) tokens: Option<TurnTokens>,
    /// What it wrote, by the row that says so.
    files: Vec<(String, Option<FileChange>)>,
    /// The person said no, and nothing came of the model since.
    is_denied: bool,
    /// They said why, and that goes next.
    has_note: bool,
    /// It did not take a message, and is given no other.
    is_shut: bool,
    /// `agy` answered its message, as another one was on its way.
    is_passed_on: bool,
    /// Nothing was said or done yet.
    is_untouched: bool,
    /// The rows of the step that is being said.
    pub(super) rows: Vec<(BlockKind, String)>,
    /// No message began it: something that went on behind had the model called on again.
    pub(super) is_woken: bool,
    /// A subagent asked the person, which began it: the model was not called on yet.
    pub(super) is_unwoken: bool,
    /// What its message had taken before it.
    base: Option<TurnTokens>,
    /// The model said all it had to, and only subagents are at work.
    is_resting: bool,
    /// Those of an attempt that came to nothing, for the next one to be said in.
    pub(super) spare: Vec<(BlockKind, String)>,
    /// What these said, until it is sure that it came to nothing.
    pub(super) former: Vec<Former>,
}

impl Running {
    fn total(&self) -> Option<TurnTokens> {
        sum(self.before, less(self.tokens, self.base))
    }

    /// The person said no, and nothing came of the model since.
    pub(super) fn is_denied(&self) -> bool {
        self.is_denied
    }

    /// The model said all it had to say.
    pub(super) fn has_answered(&self) -> bool {
        self.has_words() && self.attempts.has_answered()
    }

    /// The model did nothing in it: a subagent asked the person, or was heard of.
    pub(super) fn is_empty(&self) -> bool {
        self.is_woken && self.kept.woken.is_none()
    }

    /// What was said last was more than a thought, and no tool did anything since.
    pub(super) fn has_words(&self) -> bool {
        let mut rows = self.rows.iter();
        self.attempts.has_said() && rows.any(|(kind, _)| *kind == BlockKind::Text)
    }
}

/// `all` without `before`, which it has in it.
fn less(all: Option<TurnTokens>, before: Option<TurnTokens>) -> Option<TurnTokens> {
    let (Some(all), Some(before)) = (all, before) else {
        return all;
    };
    Some(TurnTokens {
        input: all.input.saturating_sub(before.input),
        output: all.output.saturating_sub(before.output),
        cache_read: all.cache_read.saturating_sub(before.cache_read),
        cache_write: all.cache_write.saturating_sub(before.cache_write),
    })
}

fn sum(one: Option<TurnTokens>, other: Option<TurnTokens>) -> Option<TurnTokens> {
    let (Some(one), Some(other)) = (one, other) else {
        return one.or(other);
    };
    Some(TurnTokens {
        input: one.input + other.input,
        output: one.output + other.output,
        cache_read: one.cache_read + other.cache_read,
        cache_write: one.cache_write + other.cache_write,
    })
}

/// The conversation's turns, the one that runs or ran last.
#[derive(Debug, Default)]
pub(super) struct Turn {
    running: Option<Running>,
    /// Something was said to the model already.
    pub(super) has_messages: bool,
    /// The last step heard in it.
    last_step: Option<u64>,
    /// The last step or call that was told, as `agy` calls it.
    pub(super) last_told: Option<String>,
    /// The same, before the model said its last step.
    pub(super) told_before: Option<String>,
    /// The service's count comes behind each of its answers.
    pub(super) counts_come: bool,
    pub(super) has_unseen_end: bool,
    /// Where the part of the one that runs begins that the past does not have yet, by the `order`
    /// of its first item; none before its message stands in the conversation.
    pub(super) told_from: Option<u64>,
    /// The last turn ended in an error.
    pub(super) has_failed: bool,
}

impl Turn {
    /// The conversation has a past, and its last turn said `last_step` last.
    pub(super) fn go_on_from(&mut self, last_step: Option<u64>, last_told: Option<String>) {
        self.last_step = last_step;
        self.last_told = last_told;
        self.has_messages = true;
    }

    /// The model says the step of the name `step`.
    pub(super) fn is_told(&mut self, step: Option<&str>) {
        if step.is_some() && self.last_told.as_deref() != step {
            self.told_before = self.last_told.take();
            self.last_told = step.map(str::to_owned);
        }
    }

    pub(super) fn begin(&mut self, kept: AgySaid, now: Timestamp, attempts: Attempts) {
        self.last_step = None;
        self.run(kept, now, attempts);
    }

    /// The model does something with no message; of the one before, if `agy` has not answered it
    /// yet, `base` was counted already.
    pub(super) fn begin_unasked(
        &mut self,
        mut kept: AgySaid,
        now: Timestamp,
        base: Option<TurnTokens>,
    ) {
        kept.after.clone_from(&self.last_told);
        let asked = base.map_or(0, |base| base.input + base.cache_read);
        let running = self.run(kept, now, Attempts::behind(asked));
        running.is_woken = true;
        running.is_unwoken = true;
        running.is_untouched = false;
        running.base = base;
    }

    fn run(&mut self, kept: AgySaid, now: Timestamp, attempts: Attempts) -> &mut Running {
        self.told_from = None;
        self.running.insert(Running {
            kept,
            started_at: now,
            attempts,
            is_given_up: false,
            is_answered: false,
            held: None,
            before: None,
            tokens: None,
            files: Vec::new(),
            is_denied: false,
            has_note: false,
            is_shut: false,
            is_passed_on: false,
            is_untouched: true,
            is_woken: false,
            is_unwoken: false,
            base: None,
            is_resting: false,
            rows: Vec::new(),
            spare: Vec::new(),
            former: Vec::new(),
        })
    }

    pub(super) fn running(&self) -> Option<&Running> {
        self.running.as_ref()
    }

    /// The model does something with no message, and that is the first of it to be shown.
    pub(super) fn begins_unasked(&self) -> bool {
        let running = self.running.as_ref();
        running.is_some_and(|running| running.is_woken) && self.told_from.is_none()
    }

    /// `step` is one that nobody heard before.
    pub(super) fn is_new_step(&self, step: Option<&str>) -> bool {
        let step = step.and_then(step_number);
        step.is_some() && step > self.last_step
    }

    /// The message that was to begin the next one was not read yet, and that is another matter.
    pub(super) fn is_put_off(&mut self) {
        self.running = None;
    }

    pub(super) fn is_resting(&self) -> bool {
        self.running
            .as_ref()
            .is_some_and(|running| running.is_resting)
    }

    pub(super) fn rest(&mut self, is_resting: bool) {
        if let Some(running) = &mut self.running {
            running.is_resting = is_resting;
        }
    }

    pub(super) fn is_running(&self) -> bool {
        self.running.is_some()
    }

    pub(super) fn running_mut(&mut self) -> Option<&mut Running> {
        self.running.as_mut()
    }

    /// The item of the message that began the one that runs.
    pub(super) fn said(&self) -> Option<&str> {
        self.running
            .as_ref()
            .map(|running| running.kept.id.as_str())
    }

    pub(super) fn started_at(&self) -> Option<Timestamp> {
        self.running.as_ref().map(|running| running.started_at)
    }

    pub(super) fn tokens(&self) -> Option<TurnTokens> {
        self.running.as_ref().and_then(Running::total)
    }

    /// Where a fork that is to leave the next message out goes back to.
    pub(super) fn reference_of_next(&self) -> Option<String> {
        if self.has_messages {
            self.last_step.map(step_name)
        } else {
            Some(BEGINNING.to_owned())
        }
    }

    /// Whether what is handed over now can still go into it.
    pub(super) fn takes_messages(&self) -> bool {
        let takes = |one: &Running| one.held.is_none() && !one.is_denied && !one.is_shut;
        self.running.as_ref().is_some_and(takes)
    }

    pub(super) fn is_shut(&self) -> bool {
        let running = self.running.as_ref();
        running.is_some_and(|running| running.is_shut)
    }

    /// What was to go into it goes behind it, in the order it was said.
    pub(super) fn shut(&mut self) {
        if let Some(running) = &mut self.running {
            running.is_shut = true;
        }
    }

    /// The person has it tried once more.
    pub(super) fn reopen(&mut self) {
        if let Some(running) = &mut self.running {
            running.is_shut = false;
        }
    }

    pub(super) fn is_held(&self) -> bool {
        let running = self.running.as_ref();
        running.is_some_and(|running| running.held.is_some())
    }

    /// The better word on what it took, with the answer to its message.
    pub(super) fn note_tokens(&mut self, answer: &Value) {
        if let Some(running) = &mut self.running {
            running.tokens = answer.get("usage").and_then(tokens).or(running.tokens);
        }
    }

    /// Its message was answered, and the turn goes on under the next one.
    pub(super) fn taken_over(&mut self, answer: &Value) {
        // Only while a tool runs is one put in: nothing is being said.
        if let Some(running) = &mut self.running {
            running.is_passed_on = true;
            let told = answer.get("usage").and_then(tokens);
            let told = less(told.or(running.tokens), running.base.take());
            running.before = sum(running.before, told);
            running.tokens = None;
            running.attempts.worked(self.counts_come);
            if let Some(held) = &mut running.held {
                held.is_answered = true;
            }
        }
    }

    pub(super) fn is_passed_on(&self) -> bool {
        let running = self.running.as_ref();
        running.is_some_and(|running| running.is_passed_on)
    }

    fn held(&self) -> Option<&Held> {
        self.running.as_ref()?.held.as_ref()
    }

    /// Whether words of `step` are more of what is held.
    pub(super) fn holds(&self, kind: BlockKind, step: Option<&str>) -> bool {
        let is_text = kind == BlockKind::Text;
        self.held()
            .is_some_and(|held| is_text && held.step.as_deref() == step)
    }

    pub(super) fn holds_error(&self) -> bool {
        self.held().is_some_and(|held| is_marked(&held.text))
    }

    pub(super) fn held_since(&self) -> Option<Timestamp> {
        self.held().map(|held| held.since)
    }

    /// What is held was the end of the turn: what comes now is of the message behind it.
    pub(super) fn has_failed_before(&self) -> bool {
        self.holds_error() && self.held().is_some_and(|held| held.is_answered)
    }

    pub(super) fn note_denied(&mut self, has_note: bool) {
        if let Some(running) = &mut self.running {
            running.is_denied = true;
            running.has_note |= has_note;
        }
    }

    /// The model said or did something new. Where nothing came before `step` in the turn, its
    /// message is the step before that: so the step before the turn is known, if nobody heard it.
    pub(super) fn note_step(&mut self, step: Option<u64>) -> Option<(String, String)> {
        self.last_step = step.or(self.last_step);
        let running = self.running.as_mut()?;
        running.is_denied = false;
        let is_first = std::mem::replace(&mut running.is_untouched, false);
        let before = step.filter(|_| is_first)?.checked_sub(2)?;
        Some((running.kept.id.clone(), step_name(before)))
    }

    /// Notes the file a row says was written, or that it was not after all.
    pub(super) fn note_file(&mut self, row: &str, call: &ToolCall) {
        let Some(running) = &mut self.running else {
            return;
        };
        let is_done = call.state == ToolState::Done;
        let change = is_done.then(|| call.file_change.clone()).flatten();
        match running.files.iter_mut().find(|(id, _)| id == row) {
            Some((_, known)) => *known = change,
            None if change.is_some() => running.files.push((row.to_owned(), change)),
            None => {}
        }
    }
}

/// What a notice of a turn's end says to a viewer that does not know its code.
pub(crate) fn words_of(code: &str) -> Option<String> {
    (code == STOPPED_BY_DENIAL).then(|| DENIAL_WORDS.to_owned())
}

/// What is said of a turn's end beside that it is over: a notice's code and its values.
fn told_of(
    how: &How,
    now: Timestamp,
    left_running: usize,
    is_for_message: bool,
) -> Option<AgyNotice> {
    let mut params = BTreeMap::new();
    let code = match how {
        How::Done => return None,
        How::Failed(failure) => {
            params = failure.params(now);
            notice::TURN_ERROR
        }
        How::BrokenOff => notice::TURN_INTERRUPTED,
        How::Denied => STOPPED_BY_DENIAL,
        How::Stopped if is_for_message => notice::TURN_STOPPED_FOR_PERSON,
        How::Stopped => {
            if left_running > 0 {
                params.insert(notice::TASKS.to_owned(), left_running.to_string());
            }
            notice::TURN_STOPPED
        }
    };
    Some(AgyNotice {
        code: code.to_owned(),
        params,
    })
}

/// The rows of a turn's end by the message that began it, the same whenever they are made.
pub(crate) fn end_ids(said: &str) -> (String, String) {
    (format!("{NOTICE}{said}"), format!("{END}{said}"))
}

impl AgyConversation {
    /// The answer to the last message that is in the turn.
    pub(super) fn on_turn_answered(&mut self, answer: &Value) {
        let reason = text(answer, "stopReason").unwrap_or_default();
        if let Some(running) = self.turn.running_mut() {
            running.is_answered = reason != CANCELLED;
            // It has the message, whatever was kept of its words in case it had not.
            running.kept.words = None;
        }
        self.turn.note_tokens(answer);
        let how = self.how_it_ended(reason);
        self.finish_turn(how);
    }

    pub(super) fn how_it_ended(&mut self, reason: &str) -> How {
        if let Some(failure) = self.failure_held() {
            return How::Failed(failure);
        }
        let why = self.stopping.as_ref().map(|stopping| stopping.why);
        let is_denied = self.turn.running_mut().is_some_and(|turn| turn.is_denied);
        match reason {
            _ if why == Some(Why::Unreadable) => How::Failed(Failure::unreadable()),
            CANCELLED => How::Stopped,
            _ if is_denied => How::Denied,
            "end_turn" | "" => How::Done,
            other => How::Failed(Failure::other(other)),
        }
    }

    /// The turn is over: what is open is settled, the end is told, and what waited for it goes on.
    pub(super) fn finish_turn(&mut self, how: How) {
        self.finish_with(how, false);
        self.goes_on_asking();
    }

    /// `goes_on`: `agy` did not say so, and its subagents may be at work yet. They are as well
    /// where the model's request failed: that ends the turn at once.
    pub(super) fn finish_with(&mut self, how: How, goes_on: bool) {
        if !self.turn.is_running() {
            return;
        }
        let how = match (self.failure_held(), how) {
            (Some(failure), _) => How::Failed(failure),
            (None, how) => how,
        };
        self.timers.cancel(&Purpose::Stuck);
        self.sure_of_words();
        let is_unread = |sent: &Sent| sent.is_steer && !sent.is_heard;
        let is_answered = self.turn.running_mut().is_some_and(|turn| turn.is_answered);
        if is_answered || !self.sent.first().is_some_and(is_unread) {
            self.show_sent();
        }
        self.release_held();
        self.stream_is_over();
        let reason = how.reason();
        let is_alive = self.stopping.is_none() && !matches!(how, How::Stopped | How::BrokenOff);
        if is_alive {
            self.tools_go_on_alone();
        }
        let is_stopped_by_person = self.is_stopped_by_person();
        let is_unsaid = goes_on;
        let goes_on = is_unsaid || (is_alive && reason == TurnEndReason::Error);
        if goes_on && self.cards.is_waiting() {
            self.subagents.goes_on(self.now);
        } else {
            for line in self.cancel_cards() {
                if is_alive {
                    self.send_line(line);
                }
            }
        }
        self.settle_tools(reason, goes_on, is_unsaid);
        if let Some(said) = self.turn.said().map(str::to_owned) {
            self.plan_is_ready(&said, reason);
        }
        self.tell_end(&how);
        let has_worked = self.turn.tokens().is_some();
        self.turn.running = None;
        self.turn.has_unseen_end = true;
        self.turn.has_failed = reason == TurnEndReason::Error;
        self.controls.turn_ended();
        self.stopping = None;
        self.timers.cancel(&Purpose::Stop);
        self.timers.cancel(&Purpose::Quiet);
        if how != How::BrokenOff {
            self.take_back(is_answered);
        }
        // It may have come to its end by itself as they stopped it.
        let is_stopped = how == How::Stopped || is_stopped_by_person;
        if is_stopped && self.person == PersonMessages::AtOnce {
            // The daemon's own messages start no turn before the person's next word, or a turn that
            // goes on without it.
            self.queue.hold_daemons();
            self.is_held_for_message = !is_stopped_by_person;
        }
        self.follow_end(&how, has_worked);
        if is_stopped_by_person {
            self.never_again();
        } else {
            self.try_again();
        }
        if self.is_closing {
            self.request(AgyRequest::Close);
        }
    }

    fn tell_end(&mut self, how: &How) {
        let why = self.stopping.as_ref().map(|stopping| stopping.why);
        let is_for_message = why == Some(Why::Message);
        let left_running = self.tools.running_count();
        let now = self.now;
        let cut = self.said_last().filter(|_| *how != How::Done);
        let Some(running) = self.turn.running_mut() else {
            return;
        };
        if running.is_empty() {
            return;
        }
        let told = told_of(how, now, left_running, is_for_message)
            // The reason goes next, and the turn that answers it says the rest.
            .filter(|_| *how != How::Denied || !running.has_note);
        let mut files = Vec::new();
        for (_, change) in std::mem::take(&mut running.files) {
            if let Some(change) = change {
                note_change(&mut files, change);
            }
        }
        let mut kept = running.kept.clone();
        kept.turn = Some(AgyTurnKept {
            ended_at: now,
            reason: how.reason(),
            tokens: running.total(),
            notice: told.clone(),
        });
        kept.cut = cut;
        let end = ItemBody::TurnEnd {
            reason: how.reason(),
            files,
            duration_ms: u32::try_from(millis_between(running.started_at, now)).ok(),
            tokens: running.total(),
            cost_usd: None,
        };
        let (notice_id, end_id) = end_ids(&kept.id);
        self.keep_said(kept);
        if let Some(AgyNotice { code, params }) = told {
            let words = words_of(&code);
            self.add_row(notice_id, ItemBody::Notice { code, params }, words);
        }
        self.add_row(end_id, end, None);
    }

    /// The model said something in the turn that runs.
    pub fn is_saying(&self) -> bool {
        let running = self.turn.running();
        running.is_some_and(|running| !running.rows.is_empty())
    }

    /// The message whose turn runs, with what the model said last: whoever is to be gone before
    /// the turn is over keeps that.
    pub fn unfinished(&self) -> Option<AgySaid> {
        let running = self.turn.running()?;
        let cut = self.said_last()?;
        Some(AgySaid {
            cut: Some(cut),
            ..running.kept.clone()
        })
    }

    /// The step that the turn said last, as its rows have it.
    fn said_last(&self) -> Option<AgyCut> {
        let step = self.turn.last_step.map(step_name)?;
        let rows = &self.turn.running()?.rows;
        let words = |kind: BlockKind| {
            let (_, row) = rows.iter().find(|(of, _)| *of == kind)?;
            let entry = self.items.get(row)?;
            let shown = match &entry.item.body {
                ItemBody::Assistant { text, .. } | ItemBody::Thinking { text, .. } => text,
                _ => return None,
            };
            Some(entry.full.as_ref().unwrap_or(shown).clone())
        };
        let thought = words(BlockKind::Thinking).unwrap_or_default();
        let text = words(BlockKind::Text).unwrap_or_default();
        let is_empty = thought.is_empty() && text.is_empty();
        (!is_empty).then(|| AgyCut {
            step,
            after: self.turn.told_before.clone(),
            thought,
            text,
        })
    }

    /// What the program was given and is not answered with the turn.
    fn take_back(&mut self, is_answered: bool) {
        for sent in std::mem::take(&mut self.sent).into_iter().rev() {
            if sent.is_steer && !sent.is_heard && !is_answered {
                self.not_heard(sent);
            }
        }
    }

    /// What the end says of the account, and of what waits.
    fn follow_end(&mut self, how: &How, has_worked: bool) {
        self.trouble = None;
        let failure = match how {
            How::Failed(failure) => failure,
            // A turn that came to nothing ends the same way, but nothing was counted in it.
            How::Done if has_worked => {
                self.out.news.push(AgyNews::Worked);
                self.limit_is_over();
                return;
            }
            How::Done | How::Stopped | How::BrokenOff | How::Denied => return,
        };
        self.out.news.extend(failure.news());
        self.trouble = failure.trouble();
        if failure.holds_the_rest() {
            // It would only fail as well.
            self.hold_persons();
        }
        if let Some(limit) = failure.limit(self.now) {
            self.keep_for(Some(limit));
        }
    }

    /// The message that was to begin the turn did not go after all.
    pub(super) fn turn_never_began(&mut self) {
        self.turn.running = None;
        self.controls.turn_ended();
        self.stopping = None;
        self.timers.cancel(&Purpose::Show);
        self.timers.cancel(&Purpose::Stop);
        if self.is_closing {
            self.request(AgyRequest::Close);
        }
    }

    /// The service's answers cannot be read, however often `agy` asks.
    pub(super) fn give_up(&mut self) {
        if let Some(running) = self.turn.running_mut() {
            running.is_given_up = true;
        }
        self.stop(Why::Unreadable);
    }

    /// What the model does by itself is known again by what it began with.
    pub(super) fn note_beginning(&mut self) {
        let name = self.turn.last_told.clone();
        let running = self.turn.running_mut();
        let unnamed = running.filter(|running| running.is_woken && running.kept.woken.is_none());
        if let Some(running) = unnamed {
            running.kept.woken = name;
            let kept = running.kept.clone();
            self.keep_said(kept);
        }
    }

    /// The conversation's step of the name `step` begins: its message is known to be read.
    pub(super) fn step_begins(&mut self, step: Option<&str>) {
        self.note_beginning();
        self.note_heard();
        if !self.plans.is_waiting() {
            // They wait for the person's word on that.
            self.queue.release_held();
        }
        if let Some((message, before)) = self.turn.note_step(step.and_then(step_number))
            && let Some(entry) = self.items.get(&message)
            && entry.reference.is_none()
        {
            self.change_item(&message, |entry| refer(entry, Some(before)));
        }
    }
}
