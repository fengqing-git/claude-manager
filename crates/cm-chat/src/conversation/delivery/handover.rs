//! From a message's Enter until a turn begins with it, for which the CLI has 20 s.
//!
//! The CLI tells of what its box sent as the Enter comes. An Enter it says nothing of did
//! nothing, and the words stand in the box still: so it is while the terminal shows the CLI's
//! detailed transcript (Ctrl+O), which the plugin knows as no dialog. The plugin looks for them,
//! and where they stand Enter comes again, from the third on behind an Esc: that closes such a
//! screen and leaves the words alone. An Esc would stop a turn. During one Enter comes alone, and
//! before an Esc the plugin finds the words there twice: in a CLI that stood still it may answer
//! ahead of an Enter that waits there yet.
//!
//! The person is told that no turn came of their message, and looks. In a crew's conversation,
//! where nobody may, Enter comes for as long as the words stand there, ever more seldom. So do
//! the looks of a plugin that does not answer, while nothing waits for them any longer.
//!
//! Words that stand there no more it may have sent, or not ([`super::missing`]).

use cm_chat_proto::limits::queue_preview;
use cm_chat_proto::{Timestamp, notice};

use super::fill::Tried;
use super::missing::{Gone, HOOKS_WAIT_MS};
use super::{
    ENTER, ENTER_SEEN_MS, ENTER_WAIT_MS, FILL_WAIT_MS, Left, MAX_ASKED, NEXT_STEP_DOUBLINGS,
    NEXT_STEP_RETRY_MS, Outgoing,
};
use crate::conversation::menu::{CLOSE_WAIT_MS, ESCAPE, Holder};
use crate::conversation::queue::Entry;
use crate::conversation::reach::{ahead_of, holds};
use crate::conversation::timers::Purpose;
use crate::conversation::turn::millis_between;
use crate::conversation::typing::sanitize;
use crate::conversation::{Conversation, PersonMessages, Request};
use crate::wire::{BridgeCommand, FillRefusal};

pub(super) const HANDOVER_WAIT_MS: u64 = 20_000;
/// The CLI has this long to tell of an Enter before the plugin looks at the box.
const TOLD_WAIT_MS: u64 = 5_000;
/// The same after it was pressed again.
const TOLD_AGAIN_MS: u64 = 2_000;
/// The Enter that should have done it at the latest: Esc closed what may have held the keys.
const MAX_PRESSES: u8 = 3;
/// How often the plugin is asked about the same words at most, ever more seldom.
const MAX_LOOKS: usize = 13;

/// The message last entered, until the CLI tells of it.
#[derive(Debug, Clone)]
pub(super) struct Untold {
    outgoing: Outgoing,
    /// Its words were pasted: the box may show them as a paste, or twice.
    is_pasted: bool,
    /// The plugin saw them there before the first Enter.
    is_seen: bool,
    /// Those of messages before it, which the plugin may have put there since: the Enter then sent
    /// them instead.
    in_its_place: Vec<String>,
    /// The plugin found them there after an Enter.
    stands_in_box: bool,
    /// It did so since the last one, and was asked again since.
    is_looked_for_twice: bool,
    /// Its last Enter.
    entered_at: Timestamp,
    presses: u8,
    /// Enter comes next, not another look.
    is_press_next: bool,
    /// What the plugin was asked and did not answer yet.
    asked: Vec<String>,
    /// It let its time go by: nobody says for now whether they stand there.
    is_unanswered: bool,
    /// The next message found the box taken.
    holds_next: bool,
    /// What the CLI told since may be lost.
    is_in_doubt: bool,
}

impl Untold {
    pub(super) fn entries(&self) -> &[Entry] {
        &self.outgoing.entries
    }

    /// The CLI had nothing of it, as far as anyone knows.
    pub(super) fn is_unheard(&self) -> bool {
        self.stands_in_box || !self.is_in_doubt
    }

    /// What the box holds is it, and goes with an Enter soon.
    pub(super) fn is_on_its_way(&self) -> bool {
        self.presses <= MAX_PRESSES && !self.is_unanswered
    }

    /// Whether the CLI's `row` holds its words, and what stands ahead of them there: pasted, they
    /// may have gone along behind others.
    fn is_in(&self, row: &str) -> (bool, Option<String>) {
        let ahead = ahead_of(row, &self.outgoing.text).filter(|_| self.is_pasted);
        (ahead.is_some() || holds(row, &self.outgoing.text), ahead)
    }

    /// The next message waits for it: tried again and again it would only be in its way. A
    /// picture, which is pasted, never tries.
    pub(super) fn holds_back(&self, next: Option<&Entry>) -> bool {
        let has_images = next.is_some_and(|next| !next.images.is_empty());
        self.is_on_its_way() && (self.holds_next || has_images)
    }

    pub(super) fn stands_in_box(&self) -> bool {
        self.stands_in_box
    }

    pub(super) fn bytes(&self) -> usize {
        self.outgoing.bytes()
    }
}

/// The plugin has this long to answer the `count`th look in a row.
fn look_wait(count: usize) -> u64 {
    FILL_WAIT_MS << count.saturating_sub(MAX_ASKED)
}

/// The CLI has this long to tell of an Enter pressed again, the `presses`th.
fn told_wait(presses: u8) -> u64 {
    match presses.saturating_sub(MAX_PRESSES) {
        0 => TOLD_AGAIN_MS,
        more => NEXT_STEP_RETRY_MS << more.min(NEXT_STEP_DOUBLINGS),
    }
}

impl Conversation {
    /// `outgoing` was just entered. The box took it: it holds the message before no more, but such
    /// words may have come there since, `in_its_place`.
    pub(super) fn follow_enter(
        &mut self,
        outgoing: &Outgoing,
        tried: &Tried,
        in_its_place: Vec<String>,
    ) {
        self.untold_is_gone(if tried.is_seen {
            Gone::Empty
        } else {
            Gone::Unseen
        });
        let has_words = !outgoing.text.is_empty() && !outgoing.is_command() && !outgoing.is_exit();
        if !has_words {
            return;
        }
        self.delivery.untold = Some(Untold {
            outgoing: outgoing.clone(),
            is_pasted: tried.is_pasted,
            is_seen: tried.is_seen,
            in_its_place,
            stands_in_box: false,
            is_looked_for_twice: false,
            entered_at: self.now,
            presses: 1,
            is_press_next: false,
            asked: Vec::new(),
            is_unanswered: false,
            holds_next: false,
            is_in_doubt: false,
        });
        self.start_timer(Purpose::Untold, TOLD_WAIT_MS);
    }

    /// The Enter did what it was for.
    fn enter_was_heard(&mut self) {
        self.delivery.untold = None;
        self.timers.cancel(Purpose::Untold);
    }

    /// Nobody looks after what was entered any more.
    pub(in crate::conversation) fn forget_entered(&mut self) {
        self.enter_was_heard();
        self.forget_missing();
    }

    /// The same of a message the person stopped, or is told that nothing came of. That notice has
    /// all there is of it: it need not stand in the box for them.
    pub(super) fn leave_entered(&mut self) {
        if let Some(untold) = &self.delivery.untold {
            let Outgoing { text, images, .. } = &untold.outgoing;
            if images.is_empty() && queue_preview(text) == text {
                let left = Left {
                    words: sanitize(text),
                    is_pasted: untold.is_pasted,
                };
                self.delivery.own.note(left, false);
            }
        }
        self.enter_was_heard();
    }

    /// Some of what the CLI told is lost: words that are gone from the box it took, as far as
    /// anyone knows. Those that stand there still go on.
    pub(in crate::conversation) fn doubt_entered(&mut self) {
        self.forget_missing();
        self.reach_in_doubt();
        if let Some(untold) = &mut self.delivery.untold {
            untold.is_in_doubt = true;
        }
    }

    fn untold_is_gone(&mut self, gone: Gone) {
        self.timers.cancel(Purpose::Untold);
        let untold = self.delivery.untold.take();
        if let Some(untold) = untold.filter(|untold| !untold.is_in_doubt) {
            let (is_pasted, at) = (untold.is_pasted, untold.entered_at);
            self.words_are_gone(untold.outgoing, is_pasted, at, gone);
        }
    }

    /// Whether a prompt of the person's that says `row` may be the message entered last in other
    /// words, since a plugin of theirs may change them. It is not when it says what an earlier
    /// message did, nor when nobody saw that message in the box, or an Enter did nothing for it
    /// before: something else may have come there.
    fn may_be_changed(&self, untold: &Untold, row: &str) -> bool {
        let mut before = untold.in_its_place.iter();
        let others = self.queue.entries().iter().chain(self.delivery.going());
        let mut anew = others.chain(untold.entries());
        let is_earlier = self.is_let_go_in(row)
            || anew.any(|entry| entry.in_vain > 0 && holds(row, &entry.text))
            || before.any(|words| holds(row, words));
        untold.is_seen && untold.presses == 1 && !is_earlier
    }

    /// Whether the CLI's `row` says a message entered before the last one.
    fn is_let_go_in(&self, row: &str) -> bool {
        let delivery = &self.delivery;
        delivery.missing.is_in(row)
            || delivery.own.is_in(row)
            || delivery.unrecorded.is_late_in(row)
            || !self.reach.said_in(row).is_empty()
    }

    /// Whether the CLI's `row` says any message that was entered.
    pub(super) fn is_of_earlier(&self, row: &str) -> bool {
        let untold = self.delivery.untold.as_ref();
        untold.is_some_and(|untold| untold.is_in(row).0) || self.is_let_go_in(row)
    }

    /// The CLI took a prompt of the person's that says `row`. The keys its message was sent under.
    pub(in crate::conversation) fn prompt_was_told(&mut self, row: &str) -> Vec<String> {
        let is_followed = self.delivery.untold.is_some();
        let told = self.enter_was_told(row, true);
        let unrecorded = &mut self.delivery.unrecorded;
        unrecorded.told(row, &told, !is_followed)
    }

    /// The CLI took a prompt that says `row`, `is_persons` or as its record holds it. The words
    /// of those it had said nothing of before.
    pub(in crate::conversation) fn enter_was_told(
        &mut self,
        row: &str,
        is_persons: bool,
    ) -> Vec<String> {
        self.delivery.has_told = true;
        if !self.turn.is_running {
            self.delivery.turn_due.get_or_insert(self.now);
        }
        let mut told = Vec::new();
        let mut ahead = None;
        if let Some(untold) = &self.delivery.untold {
            let (is_in, others) = untold.is_in(row);
            ahead = others;
            if is_in || (is_persons && self.may_be_changed(untold, row)) {
                told.push(untold.outgoing.text.clone());
                self.enter_was_heard();
            }
        }
        let missing = self.delivery.missing.told(row, ahead);
        if !missing.is_empty() {
            // The next of them has a time of its own.
            self.wait_for_missing();
        }
        told.extend(missing);
        for words in &told {
            self.box_was_sent(words);
            self.reach_heard(words);
        }
        // What a turn was handed is told of after its end too.
        for words in told.iter().cloned().chain(self.reach.said_in(row)) {
            self.delivery.own.is_let_go(&words, true);
        }
        self.box_was_sent(row);
        self.queue.drop_told(|entry| holds(row, &entry.text));
        told
    }

    /// The next message found the box taken: the one before it is looked for as soon as the CLI
    /// had time to see its Enter.
    pub(super) fn next_waits(&mut self) {
        let Some(untold) = &mut self.delivery.untold else {
            return;
        };
        untold.holds_next = true;
        if untold.presses == 1 && untold.asked.is_empty() && !untold.is_press_next {
            let left = ENTER_SEEN_MS.saturating_sub(millis_between(untold.entered_at, self.now));
            self.start_timer(Purpose::Untold, left.max(1));
        }
    }

    /// As far as the conversation knows nothing but the box holds the terminal's keys, and nothing
    /// else is done to it now.
    fn is_box_free(&self) -> bool {
        matches!(self.holder(), Holder::Turn | Holder::Menu)
            && self.trust.is_none()
            && self.is_active()
            && !self.delivery.is_going()
            && !self.reach.is_settling()
            && !self.reach.is_stopping()
            && self.reach.compacting_since().is_none()
    }

    /// The CLI said nothing of the Enter in time, or the next one is due.
    pub(in crate::conversation) fn enter_untold(&mut self) {
        let is_free = self.is_box_free();
        let Some(untold) = &mut self.delivery.untold else {
            return;
        };
        if !is_free {
            self.start_timer(Purpose::Untold, TOLD_AGAIN_MS);
            return;
        }
        if std::mem::take(&mut untold.is_press_next) {
            self.enter_again();
            return;
        }
        let asked = untold.asked.len();
        if asked < MAX_LOOKS {
            self.look_for_entered();
        }
        if asked >= self.delivery.patience() {
            self.entered_unanswered();
        }
    }

    /// Nobody says for now whether the words stand there: nothing waits for them any longer.
    fn entered_unanswered(&mut self) {
        self.delivery.is_silent = true;
        if let Some(untold) = &mut self.delivery.untold {
            untold.is_unanswered = true;
            untold.holds_next = false;
        }
        self.pump();
    }

    /// The plugin says something of the box again: it is asked anew what it did not answer.
    pub(super) fn plugin_answers(&mut self) {
        let untold = self.delivery.untold.as_mut();
        if let Some(untold) = untold.filter(|untold| untold.is_unanswered) {
            untold.is_unanswered = false;
            untold.asked.clear();
            self.start_timer(Purpose::Untold, ENTER_WAIT_MS);
        }
    }

    /// The CLI took a prompt, and runs the person's hooks before its turn. It tells nothing of what
    /// is entered meanwhile until they are over.
    pub(super) fn is_turn_due(&self) -> bool {
        let is_due = |at: Timestamp| millis_between(at, self.now) < HOOKS_WAIT_MS;
        self.delivery.turn_due.is_some_and(is_due)
    }

    /// An Esc now would stop a turn, or one that is about to begin: the CLI has a prompt, or may
    /// have one it does not tell of yet.
    fn is_turn_to_come(&self) -> bool {
        let untold = self.delivery.untold.as_ref();
        let ours = untold.map_or(&[][..], Untold::entries);
        let mut entered = self.delivery.unrecorded.entries();
        self.turn.is_running
            || self.is_turn_due()
            || self.delivery.missing.entries().next().is_some()
            || entered.any(|entry| ours.iter().all(|own| own.id != entry.id))
    }

    fn look_for_entered(&mut self) {
        let Some(untold) = &self.delivery.untold else {
            return;
        };
        let (outgoing, is_pasted) = (untold.outgoing.clone(), untold.is_pasted);
        let asked = self.ask_about_words(&outgoing, true, is_pasted);
        if let Some(untold) = &mut self.delivery.untold {
            untold.asked.push(asked);
            let wait = look_wait(untold.asked.len());
            self.start_timer(Purpose::Untold, wait);
        }
    }

    fn enter_again(&mut self) {
        let Some(untold) = &mut self.delivery.untold else {
            return;
        };
        untold.presses = untold.presses.saturating_add(1);
        untold.is_looked_for_twice = false;
        untold.entered_at = self.now;
        let wait = told_wait(untold.presses);
        let entries = untold.outgoing.entries.clone();
        self.delivery.entered_at = Some(self.now);
        self.request(Request::Type(ENTER.to_owned()));
        self.handed_anew(&entries);
        if !self.turn.is_running {
            self.note_handover();
        }
        self.start_timer(Purpose::Untold, wait);
    }

    /// The plugin's answer about words that were entered; false when it is not about them.
    pub(super) fn entered_looked_for(
        &mut self,
        request_id: &str,
        is_filled: bool,
        refusal: Option<FillRefusal>,
    ) -> bool {
        let Some(untold) = &mut self.delivery.untold else {
            return false;
        };
        if !untold.asked.iter().any(|id| id == request_id) {
            return false;
        }
        untold.asked.clear();
        untold.is_unanswered = false;
        match refusal {
            _ if is_filled => self.words_stand_there(),
            Some(refusal @ (FillRefusal::Absent | FillRefusal::Draft)) => {
                self.untold_is_gone(if refusal == FillRefusal::Absent {
                    Gone::Empty
                } else {
                    Gone::Else
                });
                self.pump();
            }
            refusal => {
                let is_menu = refusal == Some(FillRefusal::Dialog) && self.holder() == Holder::Menu;
                if is_menu && self.menu.is_none() {
                    self.note_menu(None);
                }
                self.start_timer(Purpose::Untold, FILL_WAIT_MS);
            }
        }
        true
    }

    fn words_stand_there(&mut self) {
        let (is_free, is_running) = (self.is_box_free(), self.is_turn_to_come());
        let is_persons_to_see = self.person == PersonMessages::AfterTurn;
        let Some(untold) = &mut self.delivery.untold else {
            return;
        };
        untold.stands_in_box = true;
        let is_again = untold.presses > 1 && !is_running;
        let wait = if !is_free {
            TOLD_AGAIN_MS
        } else if !is_again {
            untold.is_press_next = true;
            ENTER_WAIT_MS
        } else if is_persons_to_see && untold.presses >= MAX_PRESSES {
            // Nothing moves them: that is said once their time is over.
            return self.timers.cancel(Purpose::Untold);
        } else if !std::mem::replace(&mut untold.is_looked_for_twice, true) {
            return self.look_for_entered();
        } else {
            untold.is_press_next = true;
            self.request(Request::Type(ESCAPE.to_owned()));
            CLOSE_WAIT_MS
        };
        self.start_timer(Purpose::Untold, wait);
    }

    pub(in crate::conversation) fn note_handover(&mut self) {
        self.turn.is_awaiting = true;
        self.start_timer(Purpose::Handover, HANDOVER_WAIT_MS);
    }

    /// Nothing came of the Enter in time.
    pub(in crate::conversation) fn handover_timed_out(&mut self) {
        let is_followed = self.turn.is_awaiting || self.delivery.unrecorded.is_awaited();
        if is_followed && (self.reach.compacting_since().is_some() || self.reach.is_settling()) {
            // Nothing is read before that is over, nor is it known what goes in next.
            self.start_timer(Purpose::Handover, HANDOVER_WAIT_MS);
            return;
        }
        if self.turn.is_running {
            // Nor, but at its next step, before a turn is that began ahead of it.
            return;
        }
        self.delivery.is_stop_wanted = false;
        let goes_again = !self.is_turn_due() && self.missing_go_in(self.now);
        if self.person == PersonMessages::AfterTurn {
            self.leave_entered();
        }
        // The words may still stand in the terminal's box, or be gone: the person looks, since
        // sent again by themselves they could go twice.
        for message in self.delivery.unrecorded.give_up() {
            if message.is_told {
                self.look_for_refused(message.text);
                continue;
            }
            // Nobody saw it arrive: a window that lost its answer may send it again.
            for key in &message.keys {
                self.keys.unstarted(key, true);
            }
            let preview = queue_preview(&message.text);
            if !message.has_images && preview == message.text {
                self.delivery.own.is_given_up(&message.text);
            }
            self.add_notice(notice::TURN_NOT_STARTED, preview);
        }
        if self.turn.is_awaiting || goes_again {
            self.turn.is_awaiting = false;
            self.turn.is_queued_handover = false;
            self.pump();
        }
    }

    /// A turn ended: what was entered as it ran is read from now on, and has its time anew. What
    /// is unread of what the turn was handed is looked after there ([`super::super::reach`]).
    pub(in crate::conversation) fn wait_for_entered(&mut self) {
        self.delivery.unrecorded.turn_ended();
        if self.delivery.unrecorded.is_awaited() {
            self.start_timer(Purpose::Handover, HANDOVER_WAIT_MS);
        }
        self.leave_missing_to_reach();
        let untold = self.delivery.untold.as_ref();
        if untold.is_some_and(|untold| self.reach.has_any(untold.entries())) {
            self.enter_was_heard();
        }
        if let Some(untold) = &mut self.delivery.untold {
            untold.presses = 1;
            untold.is_press_next = false;
            untold.is_looked_for_twice = false;
            untold.is_unanswered = false;
            untold.asked.clear();
            self.start_timer(Purpose::Untold, TOLD_AGAIN_MS);
        }
    }

    /// A hand-over is over once its turn starts or cannot, and the record holds its words.
    pub(in crate::conversation) fn follow_handover(&mut self) {
        self.stop_as_it_starts();
        if !self.turn.is_awaiting && !self.delivery.unrecorded.is_awaited() {
            self.timers.cancel(Purpose::Handover);
        }
        self.follow_command();
    }

    /// The turn of what was stopped before it began has started, or none will.
    fn stop_as_it_starts(&mut self) {
        if self.turn.is_awaiting || !std::mem::take(&mut self.delivery.is_stop_wanted) {
            return;
        }
        if self.turn.is_running {
            self.request(Request::Bridge(BridgeCommand::STOP));
        }
    }
}
