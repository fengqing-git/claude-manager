//! What became of the commands a conversation took, by their keys: a key sent again within the
//! hour gets the first result back and does nothing a second time. Refusals are not kept: the
//! command did nothing, and may be sent again.
//!
//! Results are kept within [`KEPT_KEY_BYTES`]: an `alreadyAnswered` by its card's id alone, the
//! card told as it stands when asked again; past the bound the oldest `withdrawn` results give
//! up their message and are told as `done`. A key itself is let go only by age or count.
//!
//! A message taken back out of the queue leaves its key marked: sent again by itself under it, it
//! still goes nowhere, and whoever asks is told ([`Keys::is_withdrawn`]). One entered that no turn
//! came of is marked too, and sent again under its key it goes ([`Keys::unstarted`]).

use std::collections::VecDeque;

use cm_chat_proto::ChatCommandResult;
use cm_chat_proto::Timestamp;
use cm_chat_proto::limits::{KEPT_KEY_BYTES, KEPT_KEYS, KEY_LIFETIME_SECONDS, encoded_len};

use super::WithdrawnKey;

/// Room for a key's record beside its key and its result.
const KEY_ROOM: usize = 64;

/// A result as it is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Kept {
    Result(ChatCommandResult),
    /// `alreadyAnswered`, for the card of this id.
    Card(String),
}

impl Kept {
    fn of(result: &ChatCommandResult) -> Self {
        match result {
            ChatCommandResult::AlreadyAnswered { item } => Kept::Card(item.id.clone()),
            result => Kept::Result(result.clone()),
        }
    }

    fn bytes(&self) -> usize {
        match self {
            Kept::Result(result) => encoded_len(result).unwrap_or(0),
            Kept::Card(card) => card.len(),
        }
    }

    fn is_message(&self) -> bool {
        matches!(self, Kept::Result(ChatCommandResult::Withdrawn { .. }))
    }
}

#[derive(Debug)]
struct Taken {
    key: String,
    at: Timestamp,
    kept: Kept,
    /// What was sent under it left the queue again, and went nowhere.
    is_withdrawn: bool,
    /// What was sent under it was entered, and the conversation said that no turn came of it.
    is_unstarted: bool,
}

impl Taken {
    fn bytes(&self) -> usize {
        KEY_ROOM + self.key.len() + self.kept.bytes()
    }
}

#[derive(Debug, Default)]
pub(crate) struct Keys {
    /// Oldest first.
    taken: VecDeque<Taken>,
    /// What they take, about.
    bytes: usize,
}

impl Keys {
    pub(crate) fn bytes(&self) -> usize {
        self.bytes
    }

    fn pop_oldest(&mut self) {
        if let Some(taken) = self.taken.pop_front() {
            self.bytes -= taken.bytes();
        }
    }

    fn forget_old(&mut self, now: Timestamp) {
        let oldest = now.as_millisecond() - KEY_LIFETIME_SECONDS as i64 * 1000;
        while self
            .taken
            .front()
            .is_some_and(|taken| taken.at.as_millisecond() <= oldest)
        {
            self.pop_oldest();
        }
    }

    pub(crate) fn result_of(&mut self, key: &str, now: Timestamp) -> Option<Kept> {
        self.forget_old(now);
        self.taken
            .iter()
            .find(|taken| taken.key == key && !taken.is_unstarted)
            .map(|taken| taken.kept.clone())
    }

    pub(crate) fn remember(&mut self, key: &str, now: Timestamp, result: &ChatCommandResult) {
        self.forget_old(now);
        if let Some(at) = self.taken.iter().position(|taken| taken.key == key)
            && let Some(before) = self.taken.remove(at)
        {
            self.bytes -= before.bytes();
        }
        if self.taken.len() >= KEPT_KEYS {
            self.pop_oldest();
        }
        let taken = Taken {
            key: key.to_owned(),
            at: now,
            kept: Kept::of(result),
            is_withdrawn: false,
            is_unstarted: false,
        };
        self.bytes += taken.bytes();
        self.taken.push_back(taken);
        self.fit();
    }

    /// The message sent under `key` was taken back before it went. One sent before `/clear`, or
    /// long ago, is on no list here any more.
    pub(crate) fn withdraw(&mut self, key: &str, now: Timestamp) {
        if self.result_of(key, now).is_none() {
            self.remember(key, now, &ChatCommandResult::Done);
        }
        if let Some(taken) = self.taken.iter_mut().find(|taken| taken.key == key) {
            taken.is_withdrawn = true;
        }
    }

    /// Whether no turn came of the message sent under `key`; one may yet, where hooks of the
    /// person's take long.
    pub(crate) fn unstarted(&mut self, key: &str, is_unstarted: bool) {
        if let Some(taken) = self.taken.iter_mut().find(|taken| taken.key == key) {
            taken.is_unstarted = is_unstarted;
        }
    }

    pub(crate) fn is_unstarted(&self, key: &str) -> bool {
        self.taken
            .iter()
            .any(|taken| taken.key == key && taken.is_unstarted)
    }

    /// Whether what was sent under `key` was taken back; nothing for a key not known.
    pub(crate) fn is_withdrawn(&mut self, key: &str, now: Timestamp) -> Option<bool> {
        self.forget_old(now);
        self.taken
            .iter()
            .find(|taken| taken.key == key)
            .map(|taken| taken.is_withdrawn)
    }

    /// The keys whose message was taken back, oldest first.
    pub(crate) fn withdrawn(&mut self, now: Timestamp) -> Vec<WithdrawnKey> {
        self.forget_old(now);
        self.taken
            .iter()
            .filter(|taken| taken.is_withdrawn)
            .map(|taken| WithdrawnKey {
                key: taken.key.clone(),
                at: taken.at,
            })
            .collect()
    }

    /// The oldest messages given back go first, then, should that not do, the oldest keys.
    fn fit(&mut self) {
        let mut messages = self
            .taken
            .iter_mut()
            .filter(|taken| taken.kept.is_message());
        while self.bytes > KEPT_KEY_BYTES {
            let Some(taken) = messages.next() else { break };
            let before = taken.bytes();
            taken.kept = Kept::Result(ChatCommandResult::Done);
            self.bytes = self.bytes + taken.bytes() - before;
        }
        while self.bytes > KEPT_KEY_BYTES && self.taken.len() > 1 {
            self.pop_oldest();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: i64) -> Timestamp {
        Timestamp::from_second(seconds).expect("a time")
    }

    fn withdrawn(chars: usize) -> ChatCommandResult {
        ChatCommandResult::Withdrawn {
            text: "字".repeat(chars),
            images: Vec::new(),
        }
    }

    #[test]
    fn keeps_every_key_and_gives_up_the_oldest_messages_past_the_bound() {
        let mut keys = Keys::default();
        for index in 0..20 {
            keys.remember(&format!("k{index}"), at(index), &withdrawn(200_000));
        }
        assert!(keys.bytes() <= KEPT_KEY_BYTES, "{}", keys.bytes());
        assert_eq!(keys.taken.len(), 20);
        assert_eq!(
            keys.result_of("k0", at(30)),
            Some(Kept::Result(ChatCommandResult::Done))
        );
        assert_eq!(
            keys.result_of("k19", at(30)),
            Some(Kept::Result(withdrawn(200_000)))
        );
        keys.remember("k20", at(31), &ChatCommandResult::Queued { position: 1 });
        assert_eq!(
            keys.result_of("k20", at(32)),
            Some(Kept::Result(ChatCommandResult::Queued { position: 1 }))
        );
    }

    #[test]
    fn keeps_an_answer_that_came_too_late_by_its_card_alone() {
        let mut keys = Keys::default();
        let item = cm_chat_proto::ChatItem {
            id: "request-1".to_owned(),
            order: 3,
            at: at(0),
            fallback: None,
            body: cm_chat_proto::ItemBody::Notice {
                code: "x".repeat(100_000),
                params: Default::default(),
            },
        };
        keys.remember("k", at(0), &ChatCommandResult::AlreadyAnswered { item });
        assert!(keys.bytes() < 1024);
        assert_eq!(
            keys.result_of("k", at(1)),
            Some(Kept::Card("request-1".to_owned()))
        );
    }
}
