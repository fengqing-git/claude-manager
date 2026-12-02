//! What the service keeps of a conversation across a restart (`stage2.md`, daemon 重新啟動):
//! the messages waiting in its queue, whole, and whether a turn's end went unseen. ［繼續］
//! starts a conversation again with `--resume` and hands them back: they go once it is free.

use cm_chat_proto::limits::{MAX_IMAGES, MAX_QUEUE, MAX_SEND_CHARS, is_valid_key};
use cm_chat_proto::{ChatImage, Timestamp};

use super::{Conversation, Effects, PersonMessages};

/// A message waiting to be sent, whole, as the service keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingMessage {
    /// The key of the `send` that queued it.
    pub key: String,
    pub text: String,
    pub images: Vec<ChatImage>,
}

impl WaitingMessage {
    /// What a `send` would have queued: a key, words or images within their limits, and no
    /// slash command, which never waits.
    fn is_sound(&self) -> bool {
        let text = self.text.trim();
        is_valid_key(&self.key)
            && text.chars().count() <= MAX_SEND_CHARS
            && self.images.len() <= MAX_IMAGES
            && (!text.is_empty() || !self.images.is_empty())
            && !text.starts_with('/')
    }
}

impl Conversation {
    /// The queue, oldest first, whole: what to keep for a restart.
    pub fn waiting(&self) -> Vec<WaitingMessage> {
        if let Some(successor) = &self.successor {
            return successor.waiting();
        }
        self.reach
            .entries()
            .chain(self.queue.entries())
            .map(|entry| WaitingMessage {
                key: entry.key.clone(),
                text: entry.text.clone(),
                images: entry.images.clone(),
            })
            .collect()
    }

    /// What Claude has not taken yet, oldest first: what was handed to it during a turn and is
    /// followed until it is read, the message going in now, until its Enter, and the queue. What
    /// a conversation's daemon-side callers read as waiting: a message the box was filling has
    /// not reached Claude Code.
    pub fn untaken(&self) -> Vec<WaitingMessage> {
        if let Some(successor) = &self.successor {
            return successor.untaken();
        }
        self.reach
            .entries()
            .chain(self.delivery.going())
            .chain(self.queue.entries())
            .map(|entry| WaitingMessage {
                key: entry.key.clone(),
                text: entry.text.clone(),
                images: entry.images.clone(),
            })
            .collect()
    }

    /// Takes back what waited when the conversation was last stopped, behind anything waiting
    /// now; a message unlike any a `send` queues is left out. They go once the session is free.
    pub fn restore(
        &mut self,
        now: Timestamp,
        waiting: Vec<WaitingMessage>,
        is_unseen: bool,
    ) -> Effects {
        self.now = now;
        if let Some(successor) = &mut self.successor {
            // Its log is handed out once it is named, as `forward` does.
            let theirs = successor.restore(now, waiting, is_unseen);
            let mut effects = self.take_effects();
            effects.requests.extend(theirs.requests);
            return effects;
        }
        if self.is_ended() {
            return self.take_effects();
        }
        for message in waiting.into_iter().filter(WaitingMessage::is_sound) {
            if self.queue.len() >= MAX_QUEUE {
                break;
            }
            let mut entry = self.queue_entry(&message.key, message.text.trim(), message.images);
            entry.is_next_step = self.person != PersonMessages::AfterTurn;
            self.queue.push(entry);
        }
        self.turn.has_unseen_end |= is_unseen;
        self.pump();
        self.refresh();
        self.take_effects()
    }
}
