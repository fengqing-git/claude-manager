//! A conversation's stream as a phone follows it: each item as [`super::item`] makes it, and
//! streamed pieces only of Claude's words this phone was shown streaming, and of thinking when it
//! is shown thinking.

use std::collections::VecDeque;
use std::sync::Arc;

use async_trait::async_trait;
use cm_chat_proto::{
    ChatEvent, ChatEventBatch, ChatEventBody, ChatItem, ChatOpened, ChatRef, ChatSnapshot, ItemBody,
};
use cm_remote::api::limits::MAX_STREAMED_THINKING_BYTES;

use super::super::chats::{ChatFeed, ChatPush, Chats};
use super::super::machine::folder_name;
use super::decided::{decided_in, in_events, in_opened};
use super::items::item_with;
use super::{Sight, controls, not_crews, queue};
use crate::crew::DecidedCommands;

/// Streaming items a feed remembers at most, as the service's own redaction does.
const MAX_STREAMING: usize = 64;

/// One phone's view of one conversation's stream: each item as [`item`] makes it, and a streamed
/// piece only of Claude's words this phone was shown streaming, or of thinking with
/// [`Sight::Full`] while the item stays within [`MAX_STREAMED_THINKING_BYTES`]. A piece names its
/// item by id alone, so a piece of thinking, or of an item that began before the phone opened,
/// goes blank and keeps its `seq`; the item's whole text comes with its `itemChanged`.
#[derive(Debug, Default)]
pub(crate) struct Streaming {
    words: VecDeque<Streamed>,
    /// Of 協作's: where it works is not a phone's to know.
    is_crews: bool,
    sight: Sight,
    /// What was decided in it, as far as what is shown now tells of a decision; none in between:
    /// a phone may have it open for hours, and the notes may be long.
    decided: DecidedCommands,
}

/// An item this phone was shown streaming.
#[derive(Debug)]
struct Streamed {
    id: String,
    /// What more of thinking it may be sent; none for Claude's words.
    room: Option<usize>,
}

impl Streaming {
    pub(crate) fn of(is_crews: bool, sight: Sight) -> Self {
        Self {
            is_crews,
            sight,
            ..Self::default()
        }
    }

    fn saw(&mut self, item: &ChatItem) {
        self.words.retain(|streamed| streamed.id != item.id);
        let room = match &item.body {
            ItemBody::Assistant {
                is_streaming: true, ..
            } => Some(None),
            ItemBody::Thinking {
                is_streaming: true,
                text,
                ..
            } if self.sight == Sight::Full => {
                Some(Some(MAX_STREAMED_THINKING_BYTES.saturating_sub(text.len())))
            }
            _ => None,
        };
        if let Some(room) = room {
            if self.words.len() >= MAX_STREAMING {
                self.words.pop_front();
            }
            self.words.push_back(Streamed {
                id: item.id.clone(),
                room,
            });
        }
    }

    /// A streamed piece of item `id` as this phone gets it.
    fn piece(&mut self, id: &str, text: String) -> String {
        let Some(streamed) = self.words.iter_mut().find(|streamed| streamed.id == id) else {
            return String::new();
        };
        match &mut streamed.room {
            None => text,
            Some(room) if text.len() <= *room => {
                *room -= text.len();
                text
            }
            // Once a piece is left out, so are the rest: the item comes whole at its end.
            Some(room) => {
                *room = 0;
                String::new()
            }
        }
    }

    fn shown(&mut self, given: ChatItem) -> ChatItem {
        let mut shown = item_with(given, self.sight, &self.decided);
        if !self.is_crews {
            shown = not_crews(shown);
        }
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
                let text = self.piece(&id, text);
                ChatEventBody::TextAppended { id, text }
            }
            ChatEventBody::StatusChanged { status } => ChatEventBody::StatusChanged { status },
            ChatEventBody::ControlsChanged { controls: given } => ChatEventBody::ControlsChanged {
                controls: controls(given),
            },
            ChatEventBody::QueueChanged { queue: waiting } => ChatEventBody::QueueChanged {
                queue: queue(waiting),
            },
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

    /// [`Self::batch`] of `chat`, by what was decided in it.
    pub(crate) async fn batch_of(
        &mut self,
        chats: &dyn Chats,
        chat: &ChatRef,
        batch: ChatEventBatch,
    ) -> ChatEventBatch {
        let is_told = self.is_crews && in_events(&batch.events);
        self.decided = decided_in(chats, chat, is_told).await;
        let shown = self.batch(batch);
        self.decided = DecidedCommands::default();
        shown
    }

    /// [`Self::opened`] of `chat`, by what was decided in it.
    pub(crate) async fn opened_of(
        &mut self,
        chats: &dyn Chats,
        chat: &ChatRef,
        opened: ChatOpened,
    ) -> ChatOpened {
        let is_told = self.is_crews && in_opened(&opened);
        self.decided = decided_in(chats, chat, is_told).await;
        let shown = self.opened(opened);
        self.decided = DecidedCommands::default();
        shown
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
            provider,
            epoch,
            next,
            title,
            cwd,
            status,
            controls: controls_given,
            queue: waiting,
            items,
            earlier,
            kept,
        } = snapshot;
        ChatSnapshot {
            chat,
            provider,
            epoch,
            next,
            title,
            cwd: if self.is_crews { repository(&cwd) } else { cwd },
            status,
            controls: controls(controls_given),
            queue: queue(waiting),
            items: items.into_iter().map(|given| self.shown(given)).collect(),
            earlier,
            kept,
        }
    }
}

/// The name of the repository that `cwd`, a worktree of it or a folder itself, is of.
fn repository(cwd: &str) -> String {
    let repository = cwd
        .split_once("/.claude/worktrees/")
        .map_or(cwd, |(repository, _)| repository);
    if repository.is_empty() {
        return String::new();
    }
    folder_name(repository)
}

/// A conversation's feed as a phone receives it.
pub(crate) struct ShownFeed {
    feed: Box<dyn ChatFeed>,
    streaming: Streaming,
    /// Says what was decided in `chat`.
    chats: Arc<dyn Chats>,
    chat: ChatRef,
}

impl ShownFeed {
    /// `streaming` is the view the phone opened `chat` with.
    pub(crate) fn new(
        feed: Box<dyn ChatFeed>,
        streaming: Streaming,
        chats: Arc<dyn Chats>,
        chat: ChatRef,
    ) -> Self {
        Self {
            feed,
            streaming,
            chats,
            chat,
        }
    }
}

#[async_trait]
impl ChatFeed for ShownFeed {
    async fn next(&mut self) -> Option<ChatPush> {
        let (chats, chat) = (&*self.chats, &self.chat);
        Some(match self.feed.next().await? {
            ChatPush::Opened(opened) => {
                ChatPush::Opened(self.streaming.opened_of(chats, chat, opened).await)
            }
            ChatPush::Events(batch) => {
                ChatPush::Events(self.streaming.batch_of(chats, chat, batch).await)
            }
            ChatPush::Followed { chat } => ChatPush::Followed { chat },
            ChatPush::Lagged { next } => ChatPush::Lagged { next },
        })
    }
}
