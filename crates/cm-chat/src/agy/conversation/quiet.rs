//! What goes on behind a conversation, and turns whose end `agy` does not say for it. While a
//! command in the background or a timer goes on, a message gets no answer, for hours if need be: a
//! turn is over then once the model said all it had to and nothing follows. The next message goes
//! without a stop, which would end what goes on; `agy` answers the one before as it reads that.
//! What has the model called on again with no message begins a turn of its own.

use cm_chat_proto::TurnTokens;
use serde_json::Value;

use super::AgyConversation;
use super::timers::Purpose;
use super::turns::How;
use crate::agy::attempts::Attempts;
use crate::agy::kept::AgySaid;
use crate::agy::slash;
use crate::agy::wire::{Refused, text};
use crate::conversation::tasks::TaskState;
use crate::conversation::turn::millis_between;

/// Behind the count of an answer a tool follows within a few hundredths of a second.
const QUIET_MS: u64 = 1_500;
/// Behind words that a service without counts gave.
const UNCOUNTED_MS: u64 = 60_000;
/// Behind anything else. The model may think, or write out a whole file, without a sign of it.
const SILENT_MS: u64 = 600_000;

/// A count and the words it is of come within a few hundredths of a second.
const WITH_WORDS_MS: u64 = 5_000;

/// A message whose turn is over here, and that `agy` has yet to answer.
#[derive(Debug)]
pub(super) struct Left {
    ask: u64,
    /// What it took so far.
    tokens: Option<TurnTokens>,
}

/// What it comes to when nothing more is heard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Rest {
    Over,
    /// Subagents are at work, and the model would read a message at once.
    Resting,
    /// No turn runs, and nobody would hear that the subagents are done.
    Forgotten,
}

impl AgyConversation {
    /// Commands and timers that go on with no turn to wait for them, and subagents at work, which
    /// count as one. They end with the program, and with a stop.
    pub fn background_count(&self) -> usize {
        self.tools.running_count() + usize::from(self.has_subagents())
    }

    /// Subagents are at work, as far as anybody knows, whether a turn runs or not.
    pub(super) fn has_subagents(&self) -> bool {
        self.subagents.may_work_for(self.now).is_some()
    }

    /// Something goes on that a stop ends, whether a turn runs or not.
    pub(super) fn has_any_behind(&self) -> bool {
        self.tools.goes_on() || self.has_subagents()
    }

    /// Nobody hears when the turn is over: every message was answered before it began.
    pub(super) fn is_unasked(&self) -> bool {
        let is_woken = self.turn.running().is_some_and(|running| running.is_woken);
        is_woken && self.left.is_empty() && self.sent.is_empty()
    }

    /// `agy` will not say that the turn is over, or not for as long as something goes on.
    pub(super) fn ends_unsaid(&self) -> bool {
        self.tools.goes_on() || self.is_unasked()
    }

    /// The message that begins the turn was handed over, and `agy` has not answered the one before
    /// it: whatever it says is of that one.
    pub(super) fn is_unread_yet(&self) -> bool {
        let is_new = |sent: &super::send::Sent| !sent.is_steer && !sent.is_shown;
        !self.left.is_empty() && self.sent.first().is_some_and(is_new)
    }

    /// What is to come of the silence, and after how long; none while something is under way, or
    /// where `agy` says itself when the turn is over.
    fn rest_of(&self) -> Option<(Rest, u64)> {
        let Some(running) = self.turn.running() else {
            let left = self.subagents.may_work_for(self.now);
            let is_shown = self.subagents.is_any_running();
            return (is_shown || left.is_some()).then(|| (Rest::Forgotten, left.unwrap_or(0)));
        };
        let is_under_way = self.stopping.is_some()
            || running.is_given_up
            || running.held.is_some()
            || self.cards.is_waiting()
            || self.sent.iter().any(|sent| !sent.is_heard);
        if is_under_way {
            return None;
        }
        let subagents = self.subagents.may_work_for(self.now);
        if running.is_denied() {
            let is_kept = self.tools.has_command() || subagents.is_some() || self.is_unasked();
            return is_kept.then_some((Rest::Over, QUIET_MS));
        }
        if self.tools.is_at_work() {
            return None;
        }
        let does_nothing = running.has_answered() || running.is_empty();
        let quiet = match (does_nothing, running.has_words(), self.turn.counts_come) {
            (true, ..) => QUIET_MS,
            (false, true, false) => UNCOUNTED_MS,
            (false, ..) => SILENT_MS,
        };
        match subagents {
            Some(_) if does_nothing && !self.turn.is_resting() => Some((Rest::Resting, quiet)),
            Some(left) if self.ends_unsaid() => Some((Rest::Over, left.max(quiet))),
            Some(_) => None,
            None => self.ends_unsaid().then_some((Rest::Over, quiet)),
        }
    }

    /// `agy` said something: the silence begins anew.
    pub(super) fn is_heard_of(&mut self) {
        self.timers.cancel(&Purpose::Quiet);
        self.turn.rest(false);
    }

    pub(super) fn watch_quiet(&mut self) {
        let is_watched = self.timers.is_waiting(&Purpose::Quiet);
        match (self.rest_of(), is_watched) {
            (Some((_, after)), false) => self.start_timer(Purpose::Quiet, after),
            (None, true) => self.timers.cancel(&Purpose::Quiet),
            _ => {}
        }
    }

    pub(super) fn quiet_has_passed(&mut self) {
        match self.rest_of() {
            Some((Rest::Over, _)) => self.is_over_unsaid(),
            Some((Rest::Resting, _)) => self.turn.rest(true),
            Some((Rest::Forgotten, _)) => self.forget_subagents(),
            None => {}
        }
    }

    /// Of those still at work nobody would hear any more.
    fn forget_subagents(&mut self) {
        if self.subagents.are_forgotten(self.now) {
            self.desktop.revision += 1;
        }
    }

    /// The turn is over, and `agy` keeps its message.
    pub(super) fn is_over_unsaid(&mut self) {
        let Some(running) = self.turn.running() else {
            return;
        };
        let tokens = running.tokens;
        let how = if running.is_denied() {
            How::Denied
        } else {
            How::Done
        };
        let asks: Vec<u64> = self.sent.iter().map(|sent| sent.ask).collect();
        self.finish_with(how, true);
        if let Some(left) = self.left.last_mut().filter(|_| asks.is_empty()) {
            left.tokens = tokens.or(left.tokens);
        }
        let left = asks.into_iter().map(|ask| Left { ask, tokens });
        self.left.extend(left);
        self.goes_on_asking();
    }

    /// The turn is over, but a subagent waits for the person: that is one of its own.
    pub(super) fn goes_on_asking(&mut self) {
        if self.cards.is_waiting() {
            self.does_something();
        }
    }

    /// Something waits that may go, and only what goes on behind keeps the turn: subagents may be
    /// at work, or were long done.
    pub(super) fn makes_way(&mut self) {
        let head = self.queue.entries().first();
        let goes = head.is_some_and(|entry| !entry.is_failed && !entry.is_held);
        if goes && self.turn.is_resting() && self.ends_unsaid() {
            self.is_over_unsaid();
        }
    }

    /// What the app itself says waited for a message of the person's to go first: once that went,
    /// or goes no more, it goes on, whatever came of that.
    pub(super) fn message_goes_first(&mut self) {
        if !self.is_held_for_message || self.turn.is_running() || !self.handed.is_empty() {
            return;
        }
        if self.has_persons_next() {
            self.queue.put_held_last();
            return;
        }
        self.is_held_for_message = false;
        if !self.plans.is_waiting() && !self.controls.is_unheard() {
            self.queue.release_held();
            self.queue.bring_daemons_forward();
        }
    }

    /// The person wants something read now, and the model has nothing to do: it goes without a
    /// stop. Whether it does.
    pub(super) fn is_read_at_once(&mut self) -> bool {
        let running = self.turn.running();
        if !running.is_some_and(|running| running.has_answered() || running.is_denied()) {
            return false;
        }
        match self.rest_of() {
            Some((Rest::Over, _)) => self.is_over_unsaid(),
            Some((Rest::Resting, _)) if self.ends_unsaid() => self.is_over_unsaid(),
            Some((Rest::Resting, _)) => self.turn.rest(true),
            None if self.turn.is_resting() => {}
            // Of no turn that runs.
            Some((Rest::Forgotten, _)) | None => return false,
        }
        if !self.turn.is_running() {
            self.release();
            return true;
        }
        self.tell_now();
        self.takes_steer()
    }

    /// The answer to a message whose turn is over: it settles accounts, and ends what the model
    /// does by itself since.
    pub(super) fn is_left_answered(
        &mut self,
        id: u64,
        outcome: Result<&Value, Refused<'_>>,
    ) -> bool {
        let Some(at) = self.left.iter().position(|left| left.ask == id) else {
            return false;
        };
        let is_last = at + 1 == self.left.len();
        self.left.remove(at);
        let is_woken = self.turn.running().is_some_and(|running| running.is_woken);
        if !is_woken {
            // `agy` goes on to the next one, or has nothing left that it waits for.
            self.show_sent();
            if self.left.is_empty() && self.sent.is_empty() {
                self.subagents_are(TaskState::Done);
            }
            return true;
        }
        let nothing = Value::Null;
        let answer = outcome.unwrap_or(&nothing);
        let next = self.sent.first().map(|sent| sent.begins_turn);
        match next {
            _ if !is_last => {}
            None => self.on_turn_answered(answer),
            Some(true) if text(answer, "stopReason") != Some("cancelled") => {
                self.turn.note_tokens(answer);
                self.goes_on_with_next();
            }
            Some(true) => self.on_turn_answered(answer),
            Some(false) => self.turn.taken_over(answer),
        }
        true
    }

    /// What is to be heard in the turn that the message `words` begins.
    pub(super) fn attempts_under(&self, words: &str) -> Attempts {
        let mut attempts = Attempts::default();
        if slash::is_goal(words) || self.subagents.may_work_for(self.now).is_some() {
            attempts.has_helpers();
        } else if self.tools.may_wake() {
            attempts.may_be_woken();
        }
        attempts
    }

    /// Something may have the model called on again with no message.
    fn may_be_woken(&self) -> bool {
        !self.left.is_empty()
            || self.tools.may_wake()
            || self.has_subagents()
            || self.subagents.may_come_back(self.now)
    }

    /// The model does something. Where no turn runs that it could be of, one of its own begins:
    /// whether it did.
    pub(super) fn does_something(&mut self) -> bool {
        let is_unread = self.is_unread_yet();
        // While what goes on behind is being stopped the model may still be called on.
        let is_its_own = !self.turn.is_running() || (is_unread && self.stopping.is_none());
        if !is_its_own || !self.may_be_woken() {
            return false;
        }
        if let Some(next) = self.sent.first_mut() {
            // It goes on as one that was put into this turn, and begins its own behind it.
            next.is_steer = true;
            next.begins_turn = true;
            self.turn.is_put_off();
        }
        self.stream_is_over();
        self.controls.turn_started();
        let id = self.next_said_id();
        let base = self.left.last().and_then(|left| left.tokens);
        let said = AgySaid::unasked(&id, self.now);
        self.plan_waits();
        self.turn.begin_unasked(said, self.now, base);
        let early = self.early_count.take();
        if let Some((usage, _)) =
            early.filter(|(_, at)| millis_between(*at, self.now) < WITH_WORDS_MS)
        {
            self.on_usage(usage);
        }
        true
    }

    /// The model was called on again: by the end of a command or a timer, or of a subagent.
    pub(super) fn note_wake(&mut self) {
        if let Some(running) = self.turn.running_mut() {
            running.is_unwoken = false;
        }
        if !self.tools.take_wake() && self.subagents.one_is_done(self.now) {
            self.desktop.revision += 1;
        }
    }

    /// The person's stop came while no turn ran, and all that went on is over.
    pub(super) fn is_all_stopped(&mut self) {
        let is_idle = !self.turn.is_running() && self.stopping.is_some();
        if is_idle && self.left.is_empty() && !self.has_any_behind() {
            self.stopping = None;
            self.timers.cancel(&Purpose::Stop);
        }
    }
}
