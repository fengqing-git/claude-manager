//! What the runners of one conversation answered, by key, for the ones after them (stage2.md,
//! 執行者當掉後的重建): a rebuilt runner's engine starts without the keys its predecessor took,
//! so a key sent again after a rebuild gets its first answer here and is not carried out twice.
//! A key whose runner ended while carrying it out may or may not have been: it is answered as
//! the first time, that the runner was gone. Within one runner the engine answers keys itself.

use std::collections::VecDeque;
use std::time::Duration;

use cm_proto::chat::ChatCommandResult;
use cm_proto::chat::limits::{KEPT_KEYS, KEY_LIFETIME_SECONDS, encoded_len};
use tokio::time::Instant;

const LIFETIME: Duration = Duration::from_secs(KEY_LIFETIME_SECONDS);
/// An answer kept whole up to this size; a larger one is kept as `done`.
const MAX_KEPT_ANSWER_BYTES: usize = 4096;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Answer {
    Result(ChatCommandResult),
    /// The runner ended before it answered.
    Lost,
}

#[derive(Debug)]
struct Kept {
    key: String,
    /// Which of the conversation's runners answered it, from 0.
    generation: u32,
    at: Instant,
    answer: Answer,
}

#[derive(Debug, Default)]
pub(crate) struct Answered {
    kept: VecDeque<Kept>,
}

impl Answered {
    /// The answer an earlier runner than `generation` gave `key`.
    pub(crate) fn before(&mut self, key: &str, generation: u32, now: Instant) -> Option<Answer> {
        self.forget_old(now);
        self.kept
            .iter()
            .rev()
            .find(|kept| kept.key == key)
            .filter(|kept| kept.generation < generation)
            .map(|kept| kept.answer.clone())
    }

    pub(crate) fn put(&mut self, key: &str, generation: u32, answer: Answer, now: Instant) {
        self.forget_old(now);
        self.kept.retain(|kept| kept.key != key);
        if self.kept.len() >= KEPT_KEYS {
            self.kept.pop_front();
        }
        self.kept.push_back(Kept {
            key: key.to_owned(),
            generation,
            at: now,
            answer: slim(answer),
        });
    }

    fn forget_old(&mut self, now: Instant) {
        while self
            .kept
            .front()
            .is_some_and(|kept| now.saturating_duration_since(kept.at) >= LIFETIME)
        {
            self.kept.pop_front();
        }
    }
}

/// A message given back was given whole the first time; a large card is not kept twice.
fn slim(answer: Answer) -> Answer {
    match answer {
        Answer::Result(ChatCommandResult::Withdrawn { .. }) => {
            Answer::Result(ChatCommandResult::Done)
        }
        Answer::Result(result)
            if encoded_len(&result).unwrap_or(usize::MAX) > MAX_KEPT_ANSWER_BYTES =>
        {
            Answer::Result(ChatCommandResult::Done)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_only_what_an_earlier_runner_took() {
        let mut answered = Answered::default();
        let now = Instant::now();
        let queued = Answer::Result(ChatCommandResult::Queued { position: 1 });
        answered.put("k1", 0, queued.clone(), now);
        assert_eq!(
            answered.before("k1", 0, now),
            None,
            "the engine answers its own"
        );
        assert_eq!(answered.before("k1", 1, now), Some(queued));
        answered.put("k2", 1, Answer::Lost, now);
        assert_eq!(answered.before("k2", 2, now), Some(Answer::Lost));
        assert_eq!(answered.before("k3", 2, now), None);
        assert_eq!(answered.before("k1", 1, now + LIFETIME), None, "an hour on");
    }

    #[test]
    fn keeps_a_message_given_back_as_done() {
        let mut answered = Answered::default();
        let now = Instant::now();
        let withdrawn = ChatCommandResult::Withdrawn {
            text: "words".repeat(1000),
            images: Vec::new(),
        };
        answered.put("k", 0, Answer::Result(withdrawn), now);
        assert_eq!(
            answered.before("k", 1, now),
            Some(Answer::Result(ChatCommandResult::Done))
        );
        for index in 0..=KEPT_KEYS {
            answered.put(&format!("n{index}"), 0, Answer::Lost, now);
        }
        assert_eq!(answered.before("n0", 1, now), None, "the oldest made room");
    }
}
