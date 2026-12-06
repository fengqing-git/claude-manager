//! The daemon's own chat service (`chat::ChatService`, stage2.md §2) as the remote methods'
//! [`Chats`]. A phone is one of a conversation's viewers (`Viewer::Phone`), named and given what
//! its [`PhoneViewer`] says, so that the service redacts for it and its answers to cards carry
//! it; what the service answers is cut to what one answer to a phone holds.
//!
//! A phone's list leaves out conversations nobody had open (`isHeadless`: scripts, delegated
//! tasks, Claude Manager's own reviews), as the app's list hides them; and a conversation that
//! is not live says why nothing can be sent to it, and whether it can go on (`not_running.rs`).

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use cm_chat_proto::limits::encoded_len;
use cm_chat_proto::{
    AddChatImage, Card, CardState, ChatCommand, ChatCommandResult, ChatImageAdded, ChatImageChunk,
    ChatImageQuery, ChatItem, ChatItemsPage, ChatItemsQuery, ChatListEntry, ChatListPage,
    ChatListQuery, ChatOpened, ChatRef, ChatStarted, InstanceId, ItemTextPage, ItemTextQuery,
    OpenChat, StartChat,
};
use cm_proto::ApiError;
use cm_remote::api::limits::{ITEMS_PAGE, LIST_PAGE, MAX_BODY_BYTES, page_limit};
use tokio::sync::{broadcast, watch};

use super::chats::{
    ChatChange, ChatFeed, ChatState, Chats, Checked, ModeFor, PhoneTakeUp, PhoneViewer,
    QueuedWhole, TakenUp, WaitingCard,
};
use super::not_running;
use super::resumable::Standing;
use super::watch_feed::WatchFeed;
use crate::chat::current::ChatNow;
use crate::chat::phone_fit::fit_snapshot;
use crate::chat::{ChatService, Viewer};

/// Room in one answer for what goes around a page or a snapshot.
const AROUND: usize = 1024;
/// How long a list waits for the daemon to have started.
const STARTING_WAIT: Duration = Duration::from_secs(10);

pub(crate) struct ServiceChats {
    service: Arc<ChatService>,
    /// Counts what may change whether a conversation nothing runs can go on.
    conditions: watch::Receiver<u64>,
}

impl ServiceChats {
    pub(crate) fn new(service: Arc<ChatService>, conditions: watch::Receiver<u64>) -> Self {
        Self {
            service,
            conditions,
        }
    }
}

fn viewer(phone: &PhoneViewer) -> Viewer {
    Viewer::phone(
        &phone.phone.to_string(),
        phone.reference().name,
        phone.capabilities.clone(),
    )
}

fn fits<T: serde::Serialize>(value: &T) -> bool {
    encoded_len(value).is_ok_and(|len| len + AROUND <= MAX_BODY_BYTES)
}

/// Where the conversation stands, as the computer's checks and notifications read it.
fn state_of(now: ChatNow) -> ChatState {
    ChatState {
        title: now.title,
        status: now.status,
        controls: now.controls,
        cards: now
            .cards
            .into_iter()
            .map(|waiting| WaitingCard {
                id: waiting.card,
                card: Card {
                    ask: waiting.ask,
                    state: CardState::Pending,
                },
                since: Some(waiting.since),
            })
            .collect(),
        settled: now.settled,
        queued: now
            .queued
            .into_iter()
            .map(|queued| QueuedWhole {
                id: queued.id,
                text: queued.text,
                images: queued.images,
            })
            .collect(),
        last_line: now.last_line,
    }
}

#[async_trait]
impl Chats for ServiceChats {
    async fn open(
        &self,
        phone: &PhoneViewer,
        request: OpenChat,
    ) -> Result<(ChatOpened, Box<dyn ChatFeed>), ApiError> {
        let chat = request.chat.clone();
        let asked_epoch = request.epoch.clone();
        let mut watch = self.service.open(viewer(phone), request).await?;
        if matches!(watch.opened, ChatOpened::Events { .. }) && !fits(&watch.opened) {
            // More events than one answer holds: it starts over from a snapshot instead.
            drop(watch);
            let again = OpenChat {
                chat: chat.clone(),
                epoch: None,
                after: None,
            };
            watch = self.service.open(viewer(phone), again).await?;
        }
        if matches!(watch.opened, ChatOpened::Events { .. }) && !self.service.runs(&chat) {
            // Nothing runs it: a snapshot says where it stands now, whether it can go on too.
            drop(watch);
            let again = OpenChat {
                chat: chat.clone(),
                epoch: None,
                after: None,
            };
            watch = self.service.open(viewer(phone), again).await?;
        }
        if let ChatOpened::Snapshot(snapshot) = &mut watch.opened {
            fit_snapshot(snapshot, MAX_BODY_BYTES - AROUND);
        }
        let mut opened = watch.opened.clone();
        not_running::say_on(&self.service, &chat, &mut opened).await;
        let mut standing = Standing::default();
        standing.opened(&chat, asked_epoch.as_deref(), &opened);
        let feed = WatchFeed::new(
            watch,
            Arc::clone(&self.service),
            chat,
            standing,
            self.conditions.clone(),
        );
        Ok((opened, Box::new(feed)))
    }

    async fn list(&self, mut query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        // Which are 協作's, and no list's, is not known while the daemon starts.
        if !self.service.hidden.until_told(STARTING_WAIT).await {
            return Err(ApiError::new(
                cm_proto::ErrorCode::Busy,
                "Claude Manager is starting",
            ));
        }
        query.limit = Some(page_limit(query.limit, LIST_PAGE));
        self.service
            .list_kept(query, |entry| !entry.is_headless)
            .await
    }

    /// Fewer items when the page would not fit one answer, its `earlier` then the service's
    /// own for what it left.
    async fn items(
        &self,
        phone: &PhoneViewer,
        query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError> {
        let viewer = viewer(phone);
        let mut limit = page_limit(query.limit, ITEMS_PAGE);
        loop {
            let asked = ChatItemsQuery {
                limit: Some(limit),
                ..query.clone()
            };
            let page = self.service.items(&viewer, asked).await?;
            if limit <= 1 || fits(&page) {
                return Ok(page);
            }
            limit /= 2;
        }
    }

    async fn item_text(
        &self,
        phone: &PhoneViewer,
        query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError> {
        self.service.item_text(&viewer(phone), query).await
    }

    async fn item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem> {
        self.service.held_item(chat, item).await
    }

    async fn image(&self, query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        self.service.image(query).await
    }

    fn add_image(
        &self,
        phone: &PhoneViewer,
        image: &AddChatImage,
    ) -> Result<ChatImageAdded, ApiError> {
        self.service.add_image(&viewer(phone), image)
    }

    async fn start(&self, phone: &PhoneViewer, start: StartChat) -> Result<ChatStarted, ApiError> {
        self.service.start(&viewer(phone), start).await
    }

    async fn command(
        &self,
        phone: &PhoneViewer,
        command: ChatCommand,
        checked: Checked,
    ) -> Result<ChatCommandResult, ApiError> {
        self.service
            .command_checked(&viewer(phone), command, Some(checked))
            .await
    }

    async fn seen(&self, chat: &ChatRef) -> Result<(), ApiError> {
        self.service.seen(chat).await
    }

    fn is_crews(&self, chat: &ChatRef) -> bool {
        self.service
            .hidden
            .is_hidden(&chat.session.to_ascii_lowercase())
    }

    fn are_crews_known(&self) -> bool {
        self.service.hidden.is_told()
    }

    async fn current(&self, chat: &ChatRef) -> Option<ChatState> {
        self.service.current(chat).await.ok().map(state_of)
    }

    async fn resume(
        &self,
        phone: &PhoneViewer,
        take_up: PhoneTakeUp,
        mode_for: ModeFor,
    ) -> Result<TakenUp, ApiError> {
        self.service
            .take_up_for_phone(&viewer(phone), take_up, mode_for)
            .await
    }

    async fn not_live(&self, chat: &ChatRef) -> ApiError {
        // Live since it was looked at: the phone tries again.
        self.service.not_live(chat).unwrap_or_else(|| {
            ApiError::new(
                cm_proto::ErrorCode::Busy,
                "the conversation started meanwhile",
            )
        })
    }

    fn live(&self, account: InstanceId) -> Vec<ChatListEntry> {
        self.service.live_list(account)
    }

    fn subscribe(&self) -> broadcast::Receiver<ChatChange> {
        self.service.subscribe()
    }

    fn subscribe_crews_seen(&self) -> Option<broadcast::Receiver<ChatRef>> {
        Some(self.service.subscribe_hidden_seen())
    }
}

#[cfg(test)]
mod tests {
    use cm_chat_proto::{
        CardAsk, ChatControls, ChatStatus, ConversationState, PermissionModeId, Timestamp,
    };

    use super::*;
    use crate::chat::current::{QueuedWhole as Whole, WaitingCard as Waiting};

    #[test]
    fn where_a_conversation_stands_reads_as_the_checks_take_it() {
        let ask = CardAsk::Question {
            questions: Vec::new(),
        };
        let now = ChatNow {
            chat: ChatRef {
                instance: uuid::Uuid::nil().into(),
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            title: "Fix login".into(),
            status: ChatStatus {
                state: ConversationState::NeedsAnswer,
                need: None,
                is_live: true,
                turn_started_at: None,
                turn_tokens: 0,
                cannot_send: None,
                cannot_resume: None,
                is_unseen: false,
                engine_block: None,
            },
            mode: Some(PermissionModeId::Plan),
            model: None,
            controls: ChatControls {
                mode: Some(PermissionModeId::Plan),
                ..ChatControls::default()
            },
            cards: vec![Waiting {
                card: "c1".into(),
                ask: ask.clone(),
                since: Timestamp::UNIX_EPOCH,
            }],
            settled: vec!["c0".into()],
            queued: vec![Whole {
                id: "q1".into(),
                text: "the whole message".into(),
                images: Vec::new(),
            }],
            last_line: Some("Done.".into()),
            is_watched: false,
        };
        let state = state_of(now);
        let waiting = state.waiting("c1").expect("still waits");
        assert_eq!(waiting.card.ask, ask);
        assert_eq!(waiting.since, Some(Timestamp::UNIX_EPOCH));
        assert!(state.is_settled("c0") && !state.is_settled("c1"));
        assert_eq!(state.queued[0].text, "the whole message");
        assert_eq!(state.controls.mode, Some(PermissionModeId::Plan));
        assert_eq!(state.last_line.as_deref(), Some("Done."));
    }

    #[test]
    fn a_phone_is_the_viewer_its_pairing_named() {
        let phone = PhoneViewer {
            phone: uuid::Uuid::from_bytes([7; 16]),
            name: "Zoe 的 iPhone".into(),
            capabilities: super::super::chats::viewer_capabilities(false),
        };
        let seen = viewer(&phone);
        assert_eq!(seen.id, phone.id());
        assert_eq!(seen.reference(), phone.reference());
        assert!(!seen.is_desktop());
        assert!(!seen.has(cm_chat_proto::Capability::FullAccess));
    }
}
