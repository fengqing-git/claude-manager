use std::collections::HashMap;

use cm_chat_proto::{ChatEventBatch, ChatOpened, ChatRef, OpenChat};

use super::accounts::AccountsEvent;
use super::chat::{PanelChanges, WatchChatPanel};
use super::conversation::ChatWatch;
use super::crew::{CrewChange, CrewFollowing, CrewTaskEvents, FollowCrewTask};
use super::event::{ApiEvent, ComputerEvent, SESSION_STREAM, SessionEvent, Watching};
use super::list::{ListChanges, WatchList};
use super::terminal::{ResyncChatTerminal, TerminalEvent};
use crate::channel::{Event, SubscriptionId};
use crate::rpc::{EventOrder, Subscriptions};

const FIRST_SEQUENCE: u64 = 1;

/// The phone's side of the streams: what each subscription carries, the order of its events,
/// and for a conversation, how far it got, which is where a resync starts.
#[derive(Default)]
pub(crate) struct Followed {
    order: Subscriptions,
    streams: HashMap<SubscriptionId, Stream>,
}

enum Stream {
    Session,
    Computer,
    Chat(ChatPosition),
    Accounts,
    Crew,
    /// A task's transcript.
    CrewTask(String),
    /// An account's list, as last asked.
    List(WatchList),
    /// A conversation's panel, as last asked.
    Panel(WatchChatPanel),
    /// A terminal, by its id.
    Terminal(String),
}

struct ChatPosition {
    chat: ChatRef,
    epoch: Option<String>,
    /// The chat contract's `seq` of the next event.
    next: Option<u64>,
    /// A resync is on its way: one is enough, however many batches cannot be applied meanwhile.
    is_resyncing: bool,
}

pub(crate) enum Observed {
    Deliver(ApiEvent),
    /// An event of a terminal's, which names it.
    Terminal {
        terminal: String,
        event: TerminalEvent,
    },
    Resync(Resync),
    Drop,
}

/// The request that starts a stream over.
pub(crate) enum Resync {
    Computer,
    Chat(OpenChat),
    /// `accounts.watch` again, then the overview.
    Accounts,
    /// `crew.watch` again, then the overview.
    Crew,
    /// `crew.followTask` again, then `crew.transcript` with `after`.
    CrewTask(FollowCrewTask),
    /// `list.watch` again, then `list.get`.
    List(WatchList),
    /// `chat.watchPanel` again, then `chat.panel`.
    Panel(WatchChatPanel),
    /// `chatTerminal.resync`, then a fresh `screen` on the stream.
    Terminal(ResyncChatTerminal),
}

impl ChatPosition {
    fn new(chat: ChatRef, epoch: Option<String>, opened: &ChatOpened) -> Self {
        let (epoch, next) = match opened {
            ChatOpened::Events { next, .. } => (epoch, Some(*next)),
            ChatOpened::Snapshot(snapshot) => (Some(snapshot.epoch.clone()), Some(snapshot.next)),
            ChatOpened::Unknown => (None, None),
        };
        Self {
            chat,
            epoch,
            next,
            is_resyncing: false,
        }
    }

    /// Takes a batch that fits where the conversation stands: of its epoch, and not one the
    /// computer sent empty because it was too large. Anything else is fetched again.
    fn take(&mut self, body: &[u8]) -> Observed {
        let batch = match serde_json::from_slice::<ChatEventBatch>(body) {
            Ok(batch) if batch.chat == self.chat => batch,
            _ => return self.resync(),
        };
        let is_same_epoch = self
            .epoch
            .as_ref()
            .is_none_or(|epoch| *epoch == batch.epoch);
        let is_skipped = batch.events.is_empty() && self.next.is_some_and(|next| batch.next > next);
        if !is_same_epoch || is_skipped {
            return self.resync();
        }
        self.epoch = Some(batch.epoch.clone());
        self.next = Some(batch.next);
        Observed::Deliver(ApiEvent::Chat(batch))
    }

    fn resync(&mut self) -> Observed {
        if self.is_resyncing {
            return Observed::Drop;
        }
        self.is_resyncing = true;
        Observed::Resync(Resync::Chat(OpenChat {
            chat: self.chat.clone(),
            epoch: self.epoch.clone(),
            after: self.next.map(|next| next.saturating_sub(1)),
        }))
    }
}

impl Followed {
    pub(crate) fn new() -> Self {
        let mut followed = Self::default();
        followed.streams.insert(SESSION_STREAM, Stream::Session);
        followed.order.track(SESSION_STREAM, FIRST_SEQUENCE);
        followed
    }

    pub(crate) fn follow_computer(&mut self, watching: &Watching) {
        let id = watching.subscription_id();
        self.streams.insert(id, Stream::Computer);
        self.order.track(id, watching.sequence);
    }

    pub(crate) fn follow_accounts(&mut self, watching: &Watching) {
        self.unfollow_accounts();
        let id = watching.subscription_id();
        self.streams.insert(id, Stream::Accounts);
        self.order.track(id, watching.sequence);
    }

    pub(crate) fn unfollow_accounts(&mut self) {
        self.drop_streams(|stream| matches!(stream, Stream::Accounts));
    }

    pub(crate) fn follow_crew(&mut self, watching: &Watching) {
        self.unfollow_crew();
        let id = watching.subscription_id();
        self.streams.insert(id, Stream::Crew);
        self.order.track(id, watching.sequence);
    }

    pub(crate) fn unfollow_crew(&mut self) {
        self.drop_streams(|stream| matches!(stream, Stream::Crew));
    }

    pub(crate) fn follow_list(&mut self, watch: WatchList, watching: &Watching) {
        self.unfollow_list();
        let id = watching.subscription_id();
        self.streams.insert(id, Stream::List(watch));
        self.order.track(id, watching.sequence);
    }

    pub(crate) fn unfollow_list(&mut self) {
        self.drop_streams(|stream| matches!(stream, Stream::List(_)));
    }

    pub(crate) fn follow_panel(&mut self, watch: WatchChatPanel, watching: &Watching) {
        self.unfollow_panel();
        let id = watching.subscription_id();
        self.streams.insert(id, Stream::Panel(watch));
        self.order.track(id, watching.sequence);
    }

    pub(crate) fn unfollow_panel(&mut self) {
        self.drop_streams(|stream| matches!(stream, Stream::Panel(_)));
    }

    pub(crate) fn follow_task(&mut self, task: String, following: &CrewFollowing) {
        self.unfollow_task(&task);
        let id = following.subscription_id();
        self.streams.insert(id, Stream::CrewTask(task));
        self.order.track(id, following.sequence);
    }

    pub(crate) fn unfollow_task(&mut self, task: &str) {
        self.drop_streams(|stream| matches!(stream, Stream::CrewTask(one) if one == task));
    }

    /// Follows a terminal's stream from `sequence`: when `chatTerminal.open` answers, and again
    /// when `chatTerminal.resync` does.
    pub(crate) fn follow_terminal(
        &mut self,
        terminal: String,
        subscription: SubscriptionId,
        sequence: u64,
    ) {
        self.unfollow_terminal(&terminal);
        self.streams
            .insert(subscription, Stream::Terminal(terminal));
        self.order.track(subscription, sequence);
    }

    pub(crate) fn unfollow_terminal(&mut self, terminal: &str) {
        self.drop_streams(|stream| matches!(stream, Stream::Terminal(one) if one == terminal));
    }

    fn drop_streams(&mut self, is_dropped: impl Fn(&Stream) -> bool) {
        let dropped: Vec<SubscriptionId> = self
            .streams
            .iter()
            .filter(|(_, stream)| is_dropped(stream))
            .map(|(id, _)| *id)
            .collect();
        for id in dropped {
            self.streams.remove(&id);
            self.order.forget(id);
        }
    }

    pub(crate) fn follow_chat(&mut self, chat: ChatRef, epoch: Option<String>, watch: &ChatWatch) {
        self.unfollow_chat(&chat);
        let position = ChatPosition::new(chat, epoch, &watch.opened);
        let id = watch.subscription_id();
        self.streams.insert(id, Stream::Chat(position));
        self.order.track(id, watch.sequence);
    }

    pub(crate) fn unfollow_chat(&mut self, chat: &ChatRef) {
        self.drop_streams(
            |stream| matches!(stream, Stream::Chat(position) if position.chat == *chat),
        );
    }

    pub(crate) fn observe(&mut self, event: &Event) -> Observed {
        let Some(stream) = self.streams.get_mut(&event.subscription) else {
            return Observed::Drop;
        };
        match (self.order.observe(event), stream) {
            (EventOrder::Deliver, Stream::Session) => session_event(event),
            // Each session event stands on its own: take it and follow on from it.
            (EventOrder::Gap { .. }, Stream::Session) => {
                self.order
                    .track(event.subscription, event.sequence.saturating_add(1));
                session_event(event)
            }
            (EventOrder::Deliver, Stream::Computer) => Observed::Deliver(ApiEvent::Computer(
                serde_json::from_slice(&event.body).unwrap_or(ComputerEvent::Unknown),
            )),
            (EventOrder::Gap { .. }, Stream::Computer) => Observed::Resync(Resync::Computer),
            (EventOrder::Deliver, Stream::Chat(position)) => position.take(&event.body),
            (EventOrder::Gap { .. }, Stream::Chat(position)) => position.resync(),
            (EventOrder::Deliver, Stream::Accounts) => Observed::Deliver(ApiEvent::Accounts(
                serde_json::from_slice(&event.body).unwrap_or(AccountsEvent::Unknown),
            )),
            (EventOrder::Gap { .. }, Stream::Accounts) => Observed::Resync(Resync::Accounts),
            (EventOrder::Deliver, Stream::Crew) => Observed::Deliver(ApiEvent::Crew(
                serde_json::from_slice(&event.body).unwrap_or(CrewChange::Unknown),
            )),
            (EventOrder::Gap { .. }, Stream::Crew) => Observed::Resync(Resync::Crew),
            (EventOrder::Deliver, Stream::CrewTask(task)) => {
                match serde_json::from_slice::<CrewTaskEvents>(&event.body) {
                    Ok(batch) if batch.task == *task => {
                        Observed::Deliver(ApiEvent::CrewTask(batch))
                    }
                    _ => Observed::Drop,
                }
            }
            (EventOrder::Gap { .. }, Stream::CrewTask(task)) => {
                Observed::Resync(Resync::CrewTask(FollowCrewTask { task: task.clone() }))
            }
            (EventOrder::Deliver, Stream::List(_)) => {
                match serde_json::from_slice::<ListChanges>(&event.body) {
                    Ok(changes) => Observed::Deliver(ApiEvent::List(changes)),
                    Err(_) => Observed::Drop,
                }
            }
            (EventOrder::Gap { .. }, Stream::List(watch)) => {
                Observed::Resync(Resync::List(watch.clone()))
            }
            (EventOrder::Deliver, Stream::Panel(_)) => {
                match serde_json::from_slice::<PanelChanges>(&event.body) {
                    Ok(changes) => Observed::Deliver(ApiEvent::Panel(changes)),
                    Err(_) => Observed::Drop,
                }
            }
            (EventOrder::Gap { .. }, Stream::Panel(watch)) => {
                Observed::Resync(Resync::Panel(watch.clone()))
            }
            (EventOrder::Deliver, Stream::Terminal(terminal)) => {
                let terminal = terminal.clone();
                let event = serde_json::from_slice(&event.body).unwrap_or(TerminalEvent::Unknown);
                // Nothing follows an end.
                if event.is_ended() {
                    self.unfollow_terminal(&terminal);
                }
                Observed::Terminal { terminal, event }
            }
            (EventOrder::Gap { .. }, Stream::Terminal(terminal)) => {
                Observed::Resync(Resync::Terminal(ResyncChatTerminal {
                    terminal: terminal.clone(),
                }))
            }
            (EventOrder::Duplicate | EventOrder::AwaitingResend | EventOrder::Unknown, _) => {
                Observed::Drop
            }
        }
    }
}

fn session_event(event: &Event) -> Observed {
    Observed::Deliver(ApiEvent::Session(
        serde_json::from_slice(&event.body).unwrap_or(SessionEvent::Unknown),
    ))
}
