//! What became of a message, by the key its `send` went under: what a viewer asks that never
//! heard the answer, since the connection dropped under it.

use cm_chat_proto::Timestamp;

use super::Conversation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendState {
    /// This log heard of no such key within the hour one is kept.
    Unknown,
    /// It stands on the queue's list, also one that waits for the person.
    Waiting,
    /// It went in, or is on its way into the terminal's box.
    Taken,
    /// A viewer took it back out of the queue, and it went nowhere.
    Withdrawn,
}

impl Conversation {
    /// What became of the `send` under `key`; after `/clear`, also in the conversation that goes
    /// on and has no name yet, which took the queue along.
    pub fn send_state(&mut self, now: Timestamp, key: &str) -> SendState {
        if let Some(successor) = &mut self.successor {
            let theirs = successor.send_state(now, key);
            if theirs != SendState::Unknown {
                return theirs;
            }
        }
        if self.queue_view().iter().any(|entry| entry.key == key) {
            return SendState::Waiting;
        }
        match self.keys.is_withdrawn(key, now) {
            None => SendState::Unknown,
            Some(true) => SendState::Withdrawn,
            Some(false) => SendState::Taken,
        }
    }
}
