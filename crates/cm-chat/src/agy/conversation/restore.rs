//! What goes from one engine of a conversation to the next: its messages that wait, the used-up
//! limit they are kept for, and the keys of those that were taken back. What a program was given
//! and nobody heard an answer to goes again only where the conversation's past does not have it.

use cm_chat_proto::desktop::DesktopUsageLimit;
use cm_chat_proto::limits::is_valid_key;
use cm_chat_proto::{ChatCommandResult, Timestamp};

use super::AgyConversation;
use super::again::MAX_IN_VAIN;
use super::send::Sent;
use super::stop::Why;
use crate::agy::{AgyEffects, AgyWaiting};
use crate::conversation::queue::Entry;
use crate::conversation::{SendState, WaitingMessage, WithdrawnKey};

impl AgyConversation {
    /// What the program was given and nobody heard more of, but for what it was told to stop.
    fn unread(&self) -> impl Iterator<Item = &Sent> {
        let stopping = self.stopping.as_ref();
        let is_stopped = stopping.is_some_and(|stopping| stopping.why != Why::Closing);
        let sent = self.sent.iter();
        sent.filter(move |sent| !sent.is_heard && (sent.is_steer || !is_stopped))
    }

    /// What goes again where the conversation's past does not have it, and how often it went and
    /// the program was gone.
    fn unanswered(&self) -> impl Iterator<Item = (&Entry, u8)> {
        let handed = self.handed.iter().map(|entry| (entry, entry.in_vain));
        // Whoever goes on with these has another program.
        let sent = self.unread().flat_map(|sent| &sent.entries);
        handed.chain(sent.map(|entry| (entry, entry.in_vain.saturating_add(1))))
    }

    /// Every message that is to be kept for the next engine, whole, oldest first.
    pub fn waiting(&self) -> Vec<AgyWaiting> {
        let kept = |is_handed, entry: &Entry, in_vain| {
            let mut message = WaitingMessage::from(entry);
            message.is_held &= !self.is_tried_again(&entry.id);
            AgyWaiting {
                message,
                is_handed,
                in_vain,
            }
        };
        let handed = self.unanswered();
        let handed = handed.map(|(entry, in_vain)| kept(!self.is_refused, entry, in_vain));
        let waiting = self.queue.entries().iter();
        let waiting = waiting.map(|entry| kept(false, entry, entry.in_vain));
        handed.chain(waiting).collect()
    }

    /// Whether something goes as soon as a program has the conversation open, or was given to one
    /// that nobody heard an answer of.
    pub fn has_next(&self) -> bool {
        let has_queued = !self.queue.entries().is_empty() && !self.is_kept_for_person();
        has_queued || self.unanswered().next().is_some()
    }

    /// What `agy` has not taken yet, oldest first, as people read it.
    pub fn untaken(&self) -> Vec<WaitingMessage> {
        let handed = self.unanswered().map(|(entry, _)| entry);
        let waiting = handed.chain(self.queue.entries());
        waiting.map(WaitingMessage::from).collect()
    }

    /// The program is gone: what it was given and did not answer is looked for in the
    /// conversation's past once that is told again.
    pub(super) fn keep_unread(&mut self) {
        let sent = std::mem::take(&mut self.sent).into_iter();
        let unheard = sent.filter(|sent| !sent.is_heard);
        let unheard = unheard.flat_map(|sent| sent.entries);
        self.handed.extend(unheard.map(|mut entry| {
            entry.in_vain = entry.in_vain.saturating_add(1);
            entry
        }));
    }

    /// The limit messages wait for, for the desktop and for a restart.
    pub fn usage_limit(&self) -> Option<&DesktopUsageLimit> {
        self.limit.as_ref()
    }

    /// What became of the `send` under `key`.
    pub fn send_state(&mut self, now: Timestamp, key: &str) -> SendState {
        if self.queue_view().iter().any(|entry| entry.key == key) {
            return SendState::Waiting;
        }
        match self.keys.is_withdrawn(key, now) {
            None => SendState::Unknown,
            Some(true) => SendState::Withdrawn,
            Some(false) => SendState::Taken,
        }
    }

    /// What to keep for the next engine of the messages taken back within the hour, oldest first.
    pub fn withdrawn(&mut self, now: Timestamp) -> Vec<WithdrawnKey> {
        self.keys.withdrawn(now)
    }

    /// Goes on with those the engine before kept: whoever asks is still told so, and none goes
    /// when its `send` is repeated.
    pub fn take_up_withdrawn(&mut self, now: Timestamp, kept: Vec<WithdrawnKey>) {
        for WithdrawnKey { key, at } in kept {
            if is_valid_key(&key) {
                self.keys.withdraw(&key, at.min(now));
            }
        }
    }

    /// Takes back what waited when the conversation was last stopped, behind anything waiting now,
    /// also past what a `send` may queue. It goes once the conversation is open and free, or, held
    /// or kept for a used-up `limit`, once the person sends it. Before the program opens.
    pub fn restore(
        &mut self,
        now: Timestamp,
        waiting: Vec<AgyWaiting>,
        limit: Option<DesktopUsageLimit>,
        is_unseen: bool,
    ) -> AgyEffects {
        self.now = now;
        if self.is_ended() {
            return self.take_effects();
        }
        let is_alone = !self.queue.has_persons_entry();
        // What was to go in another mode waits for the person here as well, with all behind it. A
        // used-up limit comes along with what it keeps, and what went in vain says so itself.
        let mut is_for_mode = false;
        for AgyWaiting {
            message,
            is_handed,
            in_vain,
        } in waiting
        {
            if !message.is_sound() || self.keys.result_of(&message.key, now).is_some() {
                // Nothing to send, or it was sent again meanwhile.
                continue;
            }
            let mut entry = self.queue_entry(&message.key, message.text.trim(), message.images);
            entry.in_vain = in_vain;
            self.restored.push(entry.id.clone());
            if is_handed {
                self.keys
                    .remember(&message.key, now, &ChatCommandResult::Done);
                self.handed.push(entry);
                continue;
            }
            let is_kept = message.is_held && limit.is_none();
            is_for_mode |= is_kept && in_vain < MAX_IN_VAIN;
            entry.is_next_step = self.is_for_next_step(&entry);
            if is_for_mode && entry.is_next_step {
                entry.is_next_step = false;
                self.urgent.push(entry.id.clone());
            }
            entry.is_failed = is_kept && !entry.is_next_step;
            let position = self.queue.push(entry);
            // Whoever sent it may not have heard that it was taken, and sends it again.
            let taken = ChatCommandResult::Queued { position };
            self.keys.remember(&message.key, now, &taken);
        }
        self.is_kept_for_mode |= is_for_mode;
        self.turn.has_unseen_end |= is_unseen;
        if limit.is_some() {
            self.keep_for(limit);
            if is_alone || self.is_limited() {
                self.queue.hold();
            }
        }
        self.settle();
        self.take_effects()
    }

    pub(super) fn keep_for(&mut self, limit: Option<DesktopUsageLimit>) {
        if self.limit != limit {
            self.desktop.revision += 1;
            self.limit = limit;
        }
    }

    /// A turn went through: the limit is over, and what waits still waits for the person.
    pub(super) fn limit_is_over(&mut self) {
        if let Some(kept) = self.limit.clone() {
            let over = kept.resets_at.map_or(self.now, |at| at.min(self.now));
            self.keep_for(Some(DesktopUsageLimit {
                resets_at: Some(over),
                ..kept
            }));
        }
    }

    /// Nothing is kept once the person sent it or took it back.
    pub(super) fn settle_limit(&mut self) {
        if !self.queue.is_holding() {
            self.keep_for(None);
        }
    }

    /// Whether a message sent now would only fail: it waits behind those kept. Not known when it
    /// is over, the person's next message tries.
    pub(super) fn is_limited(&self) -> bool {
        let resets_at = self.limit.as_ref().and_then(|limit| limit.resets_at);
        resets_at.is_some_and(|at| at > self.now)
    }
}
