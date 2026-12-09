use std::collections::HashMap;

use cm_chat_proto::{ChatEventBatch, ChatOpened, ChatRef};

use super::accounts::AccountsEvent;
use super::chat::{PanelChanges, PanelPart};
use super::codec::{self, EncodeError};
use super::conversation::ChatWatch;
use super::crew::{CrewChange, CrewFollowing, CrewTaskEvents};
use super::error::{ApiError, BusyReason};
use super::event::{ComputerEvent, SESSION_STREAM, SessionEvent, Watching};
use super::limits::{
    MAX_BATCH_BYTES, MAX_FOLLOWED_TASKS, MAX_LAG_BYTES, MAX_OPEN_CHATS, PANEL_EVENT_BYTES,
};
use super::list::ListChanges;
use crate::channel::{Body, Event, Message, SubscriptionId};

mod terminal;

pub use terminal::EndedTerminal;

const FIRST_SEQUENCE: u64 = 1;

/// The computer's side of one session's streams: which it sends, under which subscription, and
/// the sequence number each event gets.
#[derive(Debug)]
pub struct Streams {
    next_id: u64,
    session: u64,
    computer: Option<Stream>,
    chats: HashMap<ChatRef, Stream>,
    accounts: Option<Stream>,
    crew: Option<Stream>,
    list: Option<Stream>,
    panel: Option<Stream>,
    tasks: HashMap<String, Stream>,
    /// Each open terminal by its id.
    terminals: HashMap<String, terminal::TerminalStream>,
}

#[derive(Debug, Clone, Copy)]
struct Stream {
    id: SubscriptionId,
    next: u64,
}

impl Default for Streams {
    fn default() -> Self {
        Self {
            next_id: SESSION_STREAM.0 + 1,
            session: FIRST_SEQUENCE,
            computer: None,
            chats: HashMap::new(),
            accounts: None,
            crew: None,
            list: None,
            panel: None,
            tasks: HashMap::new(),
            terminals: HashMap::new(),
        }
    }
}

impl Streams {
    pub fn new() -> Self {
        Self::default()
    }

    /// Asking again, as after a gap, keeps the subscription and its numbering.
    pub fn watch_computer(&mut self) -> Watching {
        let stream = match self.computer {
            Some(stream) => stream,
            None => {
                let stream = self.allocate();
                self.computer = Some(stream);
                stream
            }
        };
        Watching {
            subscription: stream.id.0,
            sequence: stream.next,
        }
    }

    pub fn is_watching_computer(&self) -> bool {
        self.computer.is_some()
    }

    /// Asking again, as after a gap, keeps the subscription and its numbering.
    pub fn watch_accounts(&mut self) -> Watching {
        let stream = match self.accounts {
            Some(stream) => stream,
            None => {
                let stream = self.allocate();
                self.accounts = Some(stream);
                stream
            }
        };
        Watching {
            subscription: stream.id.0,
            sequence: stream.next,
        }
    }

    pub fn unwatch_accounts(&mut self) -> Option<SubscriptionId> {
        self.accounts.take().map(|stream| stream.id)
    }

    pub fn is_watching_accounts(&self) -> bool {
        self.accounts.is_some()
    }

    /// The message to send, unless the phone does not follow the accounts.
    pub fn accounts_event(
        &mut self,
        event: &AccountsEvent,
    ) -> Result<Option<Message>, EncodeError> {
        let Some(stream) = self.accounts.as_mut() else {
            return Ok(None);
        };
        let body = codec::encode(event)?;
        Ok(Some(next_event(stream, body)))
    }

    /// Asking again, as after a gap, keeps the subscription and its numbering.
    pub fn watch_crew(&mut self) -> Watching {
        let stream = match self.crew {
            Some(stream) => stream,
            None => {
                let stream = self.allocate();
                self.crew = Some(stream);
                stream
            }
        };
        Watching {
            subscription: stream.id.0,
            sequence: stream.next,
        }
    }

    pub fn unwatch_crew(&mut self) -> Option<SubscriptionId> {
        self.crew.take().map(|stream| stream.id)
    }

    pub fn is_watching_crew(&self) -> bool {
        self.crew.is_some()
    }

    /// The message to send, unless the phone does not follow 協作. Nothing is left out for a
    /// phone that lags: whoever sends holds changes back while [`MAX_LAG_BYTES`] wait, and then
    /// says each thing as it is.
    pub fn crew_event(&mut self, change: &CrewChange) -> Result<Option<Message>, EncodeError> {
        let Some(stream) = self.crew.as_mut() else {
            return Ok(None);
        };
        let body = codec::encode(change)?;
        Ok(Some(next_event(stream, body)))
    }

    /// Asking again, as after a gap or for another account, keeps the subscription and its
    /// numbering.
    pub fn watch_list(&mut self) -> Watching {
        let stream = match self.list {
            Some(stream) => stream,
            None => {
                let stream = self.allocate();
                self.list = Some(stream);
                stream
            }
        };
        Watching {
            subscription: stream.id.0,
            sequence: stream.next,
        }
    }

    pub fn unwatch_list(&mut self) -> Option<SubscriptionId> {
        self.list.take().map(|stream| stream.id)
    }

    pub fn is_watching_list(&self) -> bool {
        self.list.is_some()
    }

    /// The message to send, unless the phone does not follow a list. Whoever sends keeps
    /// batches to [`LIST_BATCH_BYTES`](super::limits::LIST_BATCH_BYTES) and says `reload`
    /// instead of piling up more while the phone lags.
    pub fn list_event(&mut self, changes: &ListChanges) -> Result<Option<Message>, EncodeError> {
        let Some(stream) = self.list.as_mut() else {
            return Ok(None);
        };
        let body = codec::encode(changes)?;
        Ok(Some(next_event(stream, body)))
    }

    /// Asking again, as after a gap or for another conversation, keeps the subscription and its
    /// numbering.
    pub fn watch_panel(&mut self) -> Watching {
        let stream = match self.panel {
            Some(stream) => stream,
            None => {
                let stream = self.allocate();
                self.panel = Some(stream);
                stream
            }
        };
        Watching {
            subscription: stream.id.0,
            sequence: stream.next,
        }
    }

    pub fn unwatch_panel(&mut self) -> Option<SubscriptionId> {
        self.panel.take().map(|stream| stream.id)
    }

    pub fn is_watching_panel(&self) -> bool {
        self.panel.is_some()
    }

    /// The message to send, unless the phone does not follow a panel. One over
    /// [`PANEL_EVENT_BYTES`], or one while more than [`MAX_LAG_BYTES`] wait in the channel,
    /// goes out as `reload`: the phone reads `chat.panel` instead.
    pub fn panel_event(
        &mut self,
        changes: &PanelChanges,
        queued_bytes: usize,
    ) -> Result<Option<Message>, EncodeError> {
        let Some(stream) = self.panel.as_mut() else {
            return Ok(None);
        };
        let whole = if queued_bytes > MAX_LAG_BYTES {
            None
        } else {
            match codec::encode(changes) {
                Ok(body) if body.len() <= PANEL_EVENT_BYTES => Some(body),
                Ok(_) | Err(EncodeError::TooLarge { .. }) => None,
                Err(error) => return Err(error),
            }
        };
        let body = match whole {
            Some(body) => body,
            None => codec::encode(&PanelChanges {
                chat: changes.chat.clone(),
                revision: changes.revision,
                parts: vec![PanelPart::Reload],
            })?,
        };
        Ok(Some(next_event(stream, body)))
    }

    /// Follows a task's transcript. Asking again keeps the subscription and its numbering.
    pub fn follow_task(&mut self, task: &str) -> Result<CrewFollowing, ApiError> {
        let stream = match self.tasks.get(task) {
            Some(stream) => *stream,
            None if self.tasks.len() >= MAX_FOLLOWED_TASKS => {
                return Err(ApiError::Busy {
                    reason: BusyReason::Subscriptions,
                });
            }
            None => {
                let stream = self.allocate();
                self.tasks.insert(task.to_owned(), stream);
                stream
            }
        };
        Ok(CrewFollowing {
            subscription: stream.id.0,
            sequence: stream.next,
        })
    }

    pub fn unfollow_task(&mut self, task: &str) -> Option<SubscriptionId> {
        self.tasks.remove(task).map(|stream| stream.id)
    }

    pub fn is_following_task(&self, task: &str) -> bool {
        self.tasks.contains_key(task)
    }

    /// The message to send, unless the phone does not follow the task. A batch over
    /// [`MAX_BATCH_BYTES`], or one while more than [`MAX_LAG_BYTES`] wait in the channel, goes
    /// out empty: the phone fetches it with `crew.transcript`.
    pub fn task_events(
        &mut self,
        batch: &CrewTaskEvents,
        queued_bytes: usize,
    ) -> Result<Option<Message>, EncodeError> {
        let Some(stream) = self.tasks.get_mut(&batch.task) else {
            return Ok(None);
        };
        let whole = if queued_bytes > MAX_LAG_BYTES {
            None
        } else {
            match codec::encode(batch) {
                Ok(body) if body.len() <= MAX_BATCH_BYTES => Some(body),
                Ok(_) | Err(EncodeError::TooLarge { .. }) => None,
                Err(error) => return Err(error),
            }
        };
        let body = match whole {
            Some(body) => body,
            None => codec::encode(&batch.emptied())?,
        };
        Ok(Some(next_event(stream, body)))
    }

    /// Whether `chat` may be opened: it is open already, or there is room for one more.
    pub fn check_open(&self, chat: &ChatRef) -> Result<(), ApiError> {
        if self.chats.contains_key(chat) || self.chats.len() < MAX_OPEN_CHATS {
            Ok(())
        } else {
            Err(ApiError::Busy {
                reason: BusyReason::Subscriptions,
            })
        }
    }

    /// Follows `chat` from what the chat contract answered. Opening it again, as after a gap,
    /// keeps the subscription and its numbering.
    pub fn open_chat(&mut self, chat: ChatRef, opened: ChatOpened) -> Result<ChatWatch, ApiError> {
        self.check_open(&chat)?;
        let stream = match self.chats.get(&chat) {
            Some(stream) => *stream,
            None => {
                let stream = self.allocate();
                self.chats.insert(chat, stream);
                stream
            }
        };
        Ok(ChatWatch {
            subscription: stream.id.0,
            sequence: stream.next,
            opened,
        })
    }

    pub fn close_chat(&mut self, chat: &ChatRef) -> Option<SubscriptionId> {
        self.chats.remove(chat).map(|stream| stream.id)
    }

    pub fn open_chats(&self) -> impl Iterator<Item = &ChatRef> {
        self.chats.keys()
    }

    /// Stops every stream but the session's, terminals' too, which end without a word: see
    /// [`Streams::end_terminals`]. Returns the conversations that were open.
    pub fn close_all(&mut self) -> Vec<ChatRef> {
        self.computer = None;
        self.accounts = None;
        self.crew = None;
        self.list = None;
        self.panel = None;
        self.tasks.clear();
        self.terminals.clear();
        self.chats.drain().map(|(chat, _)| chat).collect()
    }

    pub fn session_event(&mut self, event: &SessionEvent) -> Result<Message, EncodeError> {
        let body = codec::encode(event)?;
        let sequence = self.session;
        self.session = sequence.saturating_add(1);
        Ok(event_message(SESSION_STREAM, sequence, body))
    }

    /// The message to send, unless the phone does not follow the computer.
    pub fn computer_event(
        &mut self,
        event: &ComputerEvent,
    ) -> Result<Option<Message>, EncodeError> {
        let Some(stream) = self.computer.as_mut() else {
            return Ok(None);
        };
        let body = codec::encode(event)?;
        Ok(Some(next_event(stream, body)))
    }

    /// The message to send, unless the phone does not follow the conversation. A batch over
    /// [`MAX_BATCH_BYTES`], or one while `queued_bytes` already wait in the channel beyond
    /// [`MAX_LAG_BYTES`], goes out empty with its `next`: the phone fetches it with `chat.open`.
    pub fn chat_events(
        &mut self,
        batch: &ChatEventBatch,
        queued_bytes: usize,
    ) -> Result<Option<Message>, EncodeError> {
        let Some(stream) = self.chats.get_mut(&batch.chat) else {
            return Ok(None);
        };
        let whole = if queued_bytes > MAX_LAG_BYTES {
            None
        } else {
            match codec::encode(batch) {
                Ok(body) if body.len() <= MAX_BATCH_BYTES => Some(body),
                Ok(_) | Err(EncodeError::TooLarge { .. }) => None,
                Err(error) => return Err(error),
            }
        };
        let body = match whole {
            Some(body) => body,
            None => codec::encode(&ChatEventBatch {
                chat: batch.chat.clone(),
                epoch: batch.epoch.clone(),
                events: Vec::new(),
                next: batch.next,
            })?,
        };
        Ok(Some(next_event(stream, body)))
    }

    fn allocate(&mut self) -> Stream {
        let id = SubscriptionId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        Stream {
            id,
            next: FIRST_SEQUENCE,
        }
    }
}

fn next_event(stream: &mut Stream, body: Body) -> Message {
    let sequence = stream.next;
    stream.next = sequence.saturating_add(1);
    event_message(stream.id, sequence, body)
}

fn event_message(subscription: SubscriptionId, sequence: u64, body: Body) -> Message {
    Message::Event(Event {
        subscription,
        sequence,
        body,
    })
}

#[cfg(test)]
#[path = "streams_tests.rs"]
mod tests;
