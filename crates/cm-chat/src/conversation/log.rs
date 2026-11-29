//! A conversation's numbered events, as far as memory keeps them (`protocol.md`, 事件與快照):
//! the newest [`KEPT_EVENTS`] within [`KEPT_EVENT_BYTES`].

use std::collections::VecDeque;

use cm_chat_proto::Timestamp;
use cm_chat_proto::limits::{
    KEPT_EVENT_BYTES, KEPT_EVENTS, MAX_EVENT_BYTES, MAX_PAGE_BYTES, MAX_PAGE_EVENTS, encoded_len,
};
use cm_chat_proto::{ChatEvent, ChatEventBody};

#[derive(Debug)]
struct Kept {
    event: ChatEvent,
    bytes: usize,
}

#[derive(Debug)]
pub struct Log {
    epoch: String,
    next: u64,
    events: VecDeque<Kept>,
    bytes: usize,
}

/// Events after a `seq`, as one page of `chat.open`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    pub events: Vec<ChatEvent>,
    /// The `seq` after the last one given.
    pub next: u64,
    pub has_later: bool,
}

/// How many bytes an event takes as JSON; one that cannot be measured counts as the most.
pub(crate) fn event_bytes(event: &ChatEvent) -> usize {
    encoded_len(event).unwrap_or(MAX_EVENT_BYTES)
}

impl Log {
    pub fn new(epoch: String) -> Self {
        Self {
            epoch,
            next: 1,
            events: VecDeque::new(),
            bytes: 0,
        }
    }

    pub fn epoch(&self) -> &str {
        &self.epoch
    }

    /// The `seq` the next event gets.
    pub fn next(&self) -> u64 {
        self.next
    }

    /// The oldest `seq` still kept; [`Log::next`] when none is.
    pub fn first(&self) -> u64 {
        self.events.front().map_or(self.next, |kept| kept.event.seq)
    }

    pub fn len(&self) -> usize {
        self.events.len()
    }

    pub fn is_empty(&self) -> bool {
        self.events.is_empty()
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub(crate) fn append(&mut self, at: Timestamp, body: ChatEventBody) -> ChatEvent {
        let event = ChatEvent {
            seq: self.next,
            at,
            body,
        };
        self.next += 1;
        let bytes = event_bytes(&event);
        self.bytes += bytes;
        self.events.push_back(Kept {
            event: event.clone(),
            bytes,
        });
        while self.events.len() > 1
            && (self.events.len() > KEPT_EVENTS || self.bytes > KEPT_EVENT_BYTES)
        {
            if let Some(dropped) = self.events.pop_front() {
                self.bytes -= dropped.bytes;
            }
        }
        event
    }

    /// The events after `after`, one page of them; `None` when some are no longer kept or
    /// `after` is not of this log.
    pub fn after(&self, after: u64) -> Option<Page> {
        if after >= self.next || after.saturating_add(1) < self.first() {
            return None;
        }
        let skip = usize::try_from(after + 1 - self.first()).ok()?;
        let mut events = Vec::new();
        let mut bytes = 0;
        for kept in self.events.iter().skip(skip) {
            let is_full = events.len() >= MAX_PAGE_EVENTS || bytes + kept.bytes > MAX_PAGE_BYTES;
            if is_full && !events.is_empty() {
                break;
            }
            bytes += kept.bytes;
            events.push(kept.event.clone());
        }
        let next = events.last().map_or(self.next, |event| event.seq + 1);
        Some(Page {
            has_later: next < self.next,
            events,
            next,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cm_chat_proto::ChatEndReason;

    fn body() -> ChatEventBody {
        ChatEventBody::Ended {
            reason: ChatEndReason::Exited,
        }
    }

    #[test]
    fn numbers_from_one_and_pages_what_follows_a_seq() {
        let mut log = Log::new("e".to_owned());
        for _ in 0..3 {
            log.append(Timestamp::UNIX_EPOCH, body());
        }
        let page = log.after(1).expect("kept");
        assert_eq!(
            page.events
                .iter()
                .map(|event| event.seq)
                .collect::<Vec<_>>(),
            [2, 3]
        );
        assert_eq!((page.next, page.has_later), (4, false));
        assert_eq!(log.after(3).map(|page| page.events.len()), Some(0));
        assert_eq!(log.after(4), None);
    }

    #[test]
    fn forgets_the_oldest_beyond_its_count() {
        let mut log = Log::new("e".to_owned());
        for _ in 0..KEPT_EVENTS + 10 {
            log.append(Timestamp::UNIX_EPOCH, body());
        }
        assert_eq!(log.len(), KEPT_EVENTS);
        assert_eq!(log.first(), 11);
        assert_eq!(log.after(9), None);
        assert!(log.after(10).is_some_and(|page| page.has_later));
    }
}
