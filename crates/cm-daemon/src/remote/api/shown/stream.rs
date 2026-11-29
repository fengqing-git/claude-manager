//! A conversation's stream as a phone follows it: each item as [`super::item`] makes it, and
//! streamed pieces only of Claude's words this phone was shown streaming.

use std::collections::VecDeque;

use async_trait::async_trait;
use cm_chat_proto::{
    ChatEvent, ChatEventBatch, ChatEventBody, ChatItem, ChatOpened, ChatSnapshot, ItemBody,
};

use super::super::chats::{ChatFeed, ChatPush};
use super::{controls, item};

/// Streaming items a feed remembers at most, as the service's own redaction does.
const MAX_STREAMING: usize = 64;

/// One phone's view of one conversation's stream: each item as [`item`] makes it, and a streamed
/// piece only of Claude's words this phone was shown streaming. A piece names its item by id
/// alone, so a piece of thinking, or of an item that began before the phone opened, goes blank
/// and keeps its `seq`; the item's whole text comes with its `itemChanged`.
#[derive(Debug, Default)]
pub(crate) struct Streaming {
    words: VecDeque<String>,
}

impl Streaming {
    fn saw(&mut self, item: &ChatItem) {
        self.words.retain(|id| *id != item.id);
        if matches!(
            item.body,
            ItemBody::Assistant {
                is_streaming: true,
                ..
            }
        ) {
            if self.words.len() >= MAX_STREAMING {
                self.words.pop_front();
            }
            self.words.push_back(item.id.clone());
        }
    }

    fn shown(&mut self, given: ChatItem) -> ChatItem {
        let shown = item(given);
        self.saw(&shown);
        shown
    }

    pub(crate) fn event(&mut self, event: ChatEvent) -> ChatEvent {
        let ChatEvent { seq, at, body } = event;
        let body = match body {
            ChatEventBody::ItemAdded { item } => ChatEventBody::ItemAdded {
                item: self.shown(item),
            },
            ChatEventBody::ItemChanged { item } => ChatEventBody::ItemChanged {
                item: self.shown(item),
            },
            ChatEventBody::TextAppended { id, text } => {
                let text = if self.words.contains(&id) {
                    text
                } else {
                    String::new()
                };
                ChatEventBody::TextAppended { id, text }
            }
            ChatEventBody::StatusChanged { status } => ChatEventBody::StatusChanged { status },
            ChatEventBody::ControlsChanged { controls: given } => ChatEventBody::ControlsChanged {
                controls: controls(given),
            },
            ChatEventBody::QueueChanged { queue } => ChatEventBody::QueueChanged { queue },
            ChatEventBody::Cleared { next } => ChatEventBody::Cleared { next },
            ChatEventBody::Ended { reason } => ChatEventBody::Ended { reason },
            ChatEventBody::Unknown => ChatEventBody::Unknown,
        };
        ChatEvent { seq, at, body }
    }

    pub(crate) fn batch(&mut self, batch: ChatEventBatch) -> ChatEventBatch {
        let ChatEventBatch {
            chat,
            epoch,
            events,
            next,
        } = batch;
        ChatEventBatch {
            chat,
            epoch,
            events: events.into_iter().map(|event| self.event(event)).collect(),
            next,
        }
    }

    /// What a phone opens with, or is given again.
    pub(crate) fn opened(&mut self, opened: ChatOpened) -> ChatOpened {
        match opened {
            ChatOpened::Events {
                events,
                next,
                has_later,
            } => ChatOpened::Events {
                events: events.into_iter().map(|event| self.event(event)).collect(),
                next,
                has_later,
            },
            ChatOpened::Snapshot(snapshot) => {
                self.words.clear();
                ChatOpened::Snapshot(Box::new(self.snapshot(*snapshot)))
            }
            ChatOpened::Unknown => ChatOpened::Unknown,
        }
    }

    fn snapshot(&mut self, snapshot: ChatSnapshot) -> ChatSnapshot {
        let ChatSnapshot {
            chat,
            epoch,
            next,
            title,
            cwd,
            status,
            controls: controls_given,
            queue,
            items,
            earlier,
        } = snapshot;
        ChatSnapshot {
            chat,
            epoch,
            next,
            title,
            cwd,
            status,
            controls: controls(controls_given),
            queue,
            items: items.into_iter().map(|given| self.shown(given)).collect(),
            earlier,
        }
    }
}

/// A conversation's feed as a phone receives it.
pub(crate) struct ShownFeed {
    feed: Box<dyn ChatFeed>,
    streaming: Streaming,
}

impl ShownFeed {
    /// `streaming` is the view the phone opened with.
    pub(crate) fn new(feed: Box<dyn ChatFeed>, streaming: Streaming) -> Self {
        Self { feed, streaming }
    }
}

#[async_trait]
impl ChatFeed for ShownFeed {
    async fn next(&mut self) -> Option<ChatPush> {
        Some(match self.feed.next().await? {
            ChatPush::Opened(opened) => ChatPush::Opened(self.streaming.opened(opened)),
            ChatPush::Events(batch) => ChatPush::Events(self.streaming.batch(batch)),
            ChatPush::Followed { chat } => ChatPush::Followed { chat },
            ChatPush::Lagged { next } => ChatPush::Lagged { next },
        })
    }
}
