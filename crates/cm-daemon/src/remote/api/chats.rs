//! The chat service as the remote methods see it: the in-process interface of stage2.md §2
//! (`ChatService`), cut down to what a phone uses; [`super::chat_service`] is the daemon's.
//! Errors are the local protocol's, as the service gives them; [`super::errors`] turns them
//! into what a phone may read.

pub(crate) use crate::chat::{ModeFor, PhoneTakeUp, TakenUp};
use async_trait::async_trait;
pub(crate) use cm_chat::conversation::Checked;
use cm_chat_proto::{
    AddChatImage, Capability, Card, CardState, ChatCommand, ChatCommandResult, ChatControls,
    ChatEventBatch, ChatImage, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItem,
    ChatItemsPage, ChatItemsQuery, ChatListEntry, ChatListPage, ChatListQuery, ChatOpened, ChatRef,
    ChatStarted, ChatStatus, InstanceId, ItemTextPage, ItemTextQuery, OpenChat, StartChat,
    ViewerRef,
};
use cm_proto::ApiError;
use tokio::sync::broadcast;

use crate::remote::secrets::PhoneId;

/// A phone as one of a conversation's viewers (`Viewer::Phone{phone}`): its answers to cards
/// carry its id and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhoneViewer {
    pub(crate) phone: PhoneId,
    pub(crate) name: String,
    /// What the chat contract lets it ask; full access only with the phone's switch.
    pub(crate) capabilities: Vec<Capability>,
}

impl PhoneViewer {
    pub(crate) fn id(&self) -> String {
        format!("phone-{}", self.phone)
    }

    pub(crate) fn reference(&self) -> ViewerRef {
        let name = cm_chat_proto::limits::cut_chars(
            &self.name,
            cm_chat_proto::limits::MAX_VIEWER_NAME_CHARS,
        );
        ViewerRef {
            id: self.id(),
            name: (!name.is_empty()).then(|| name.to_owned()),
        }
    }
}

/// What the chat contract gives a phone: version 1 without slash commands, and full access
/// only when the person at the computer turned it on for this phone.
pub(crate) fn viewer_capabilities(full_access: bool) -> Vec<Capability> {
    Capability::V1
        .iter()
        .copied()
        .filter(|capability| full_access || *capability != Capability::FullAccess)
        .collect()
}

/// What changed, as the service broadcasts it.
pub(crate) use crate::chat::ChatChange;

/// A conversation as it stands now, for the checks only the computer can make: its mode and
/// models, the cards that wait and the queue.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ChatState {
    pub(crate) title: String,
    pub(crate) status: ChatStatus,
    pub(crate) controls: ChatControls,
    /// Every card still waiting, by its item's id.
    pub(crate) cards: Vec<WaitingCard>,
    /// The cards it holds that no longer wait (answered, handed to the terminal, given up), by
    /// their items' ids: an answer to one only hears how it stands, and who answered first.
    pub(crate) settled: Vec<String>,
    /// The queued messages, whole: a viewer's queue shows only their first characters.
    pub(crate) queued: Vec<QueuedWhole>,
    /// One line of what the last turn came to, or why it failed; `None` when unknown.
    pub(crate) last_line: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WaitingCard {
    pub(crate) id: String,
    pub(crate) card: Card,
    /// When it began to wait, as its item says.
    pub(crate) since: Option<cm_chat_proto::Timestamp>,
}

/// A queued message as the service holds it, for what taking it back would answer.
#[derive(Clone, PartialEq)]
pub(crate) struct QueuedWhole {
    pub(crate) id: String,
    pub(crate) text: String,
    pub(crate) images: Vec<ChatImage>,
}

impl std::fmt::Debug for QueuedWhole {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("QueuedWhole")
            .field("id", &self.id)
            .field("images", &self.images.len())
            .finish_non_exhaustive()
    }
}

impl ChatState {
    /// The card `id`, while it still waits.
    pub(crate) fn waiting(&self, id: &str) -> Option<&WaitingCard> {
        self.cards
            .iter()
            .find(|waiting| waiting.id == id && matches!(waiting.card.state, CardState::Pending))
    }

    /// Whether the card `id` was there and no longer waits.
    pub(crate) fn is_settled(&self, id: &str) -> bool {
        self.settled.iter().any(|settled| settled == id)
    }

    /// The newest card still waiting.
    pub(crate) fn first_card(&self) -> Option<&WaitingCard> {
        self.cards
            .iter()
            .rev()
            .find(|waiting| matches!(waiting.card.state, CardState::Pending))
    }
}

/// What a viewer is pushed after it opened a conversation (the phone's share of the service's
/// `ChatPush`: the desktop's own pushes never reach a phone).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum ChatPush {
    Opened(ChatOpened),
    Events(ChatEventBatch),
    /// `/clear`: the conversation went on as `chat`; its log ended with `cleared`.
    Followed {
        chat: ChatRef,
    },
    /// The viewer fell behind and is let go: open again after `next - 1`.
    Lagged {
        next: u64,
    },
}

/// A viewer's hold on one conversation. Dropping it is the viewer leaving.
#[async_trait]
pub(crate) trait ChatFeed: Send {
    /// The next push; `None` once the conversation ended for this viewer.
    async fn next(&mut self) -> Option<ChatPush>;
}

/// The chat service's in-process interface, as far as phones use it. What it gives a viewer is
/// redacted for it; [`super::shown`] decides again what reaches the phone.
#[async_trait]
pub(crate) trait Chats: Send + Sync {
    /// `chat.open`: registers `viewer` and gives what it lacks.
    async fn open(
        &self,
        viewer: &PhoneViewer,
        request: OpenChat,
    ) -> Result<(ChatOpened, Box<dyn ChatFeed>), ApiError>;
    async fn list(&self, query: ChatListQuery) -> Result<ChatListPage, ApiError>;
    /// Without what `viewer` is not given.
    async fn items(
        &self,
        viewer: &PhoneViewer,
        query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError>;
    /// Only the texts `viewer` may read whole.
    async fn item_text(
        &self,
        viewer: &PhoneViewer,
        query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError>;
    /// Item `item` as memory holds it now, for what may be read of it; `None` when only the
    /// record has it. In process only: nothing of it goes to a phone.
    async fn item(&self, chat: &ChatRef, item: &str) -> Option<ChatItem>;
    async fn image(&self, query: ChatImageQuery) -> Result<ChatImageChunk, ApiError>;
    fn add_image(
        &self,
        viewer: &PhoneViewer,
        image: &AddChatImage,
    ) -> Result<ChatImageAdded, ApiError>;
    async fn start(&self, viewer: &PhoneViewer, start: StartChat) -> Result<ChatStarted, ApiError>;
    /// Carried out only while the conversation still stands as `checked` says, in the same
    /// step; otherwise refused with `reason: modeChanged` or `cardChanged`.
    async fn command(
        &self,
        viewer: &PhoneViewer,
        command: ChatCommand,
        checked: Checked,
    ) -> Result<ChatCommandResult, ApiError>;
    /// `chat.seen`.
    async fn seen(&self, chat: &ChatRef) -> Result<(), ApiError>;
    /// Whether it is 協作's: 監工's, or a member's.
    fn is_crews(&self, chat: &ChatRef) -> bool {
        let _ = chat;
        false
    }
    /// Whether [`Self::is_crews`] can be told yet: not while the daemon starts.
    fn are_crews_known(&self) -> bool {
        true
    }
    /// The live conversation as it stands; `None` when it is not live.
    async fn current(&self, chat: &ChatRef) -> Option<ChatState>;
    /// Why a command to `chat`, which [`Self::current`] found not live, is not carried out: it
    /// runs where only that place sends to it (`busy`, `inUse`), it ended, or it is not known.
    async fn not_live(&self, chat: &ChatRef) -> ApiError {
        let _ = chat;
        ApiError::not_found("conversation", "?")
    }
    /// `chat.resume`: takes up again the conversation `take_up` names, which runs nowhere, in
    /// the mode `mode_for` gives for the one it last ran in. One the service runs already comes
    /// back as it is, for the caller to send the message to.
    async fn resume(
        &self,
        viewer: &PhoneViewer,
        take_up: PhoneTakeUp,
        mode_for: ModeFor,
    ) -> Result<TakenUp, ApiError> {
        let _ = (viewer, take_up, mode_for);
        Err(
            ApiError::invalid_request("conversations are not taken up here")
                .with_param("reason", "unsupported"),
        )
    }
    /// Every change from now on.
    fn subscribe(&self) -> broadcast::Receiver<ChatChange>;
    /// The account's live conversations, as `chat.list` gives them.
    fn live(&self, _account: InstanceId) -> Vec<ChatListEntry> {
        Vec::new()
    }
    /// Every conversation of 協作's the person sees from now on, which no list shows.
    fn subscribe_crews_seen(&self) -> Option<broadcast::Receiver<ChatRef>> {
        None
    }
}

/// The reasons the service gives when a command no longer stands as it was checked.
pub(crate) const MODE_CHANGED: &str = "modeChanged";
pub(crate) const CARD_CHANGED: &str = "cardChanged";

/// For tests of the connection alone: no conversation runs, and every request says so.
#[cfg(test)]
pub(crate) struct NoChats(broadcast::Sender<ChatChange>);

#[cfg(test)]
impl NoChats {
    pub(crate) fn new() -> Self {
        Self(broadcast::channel(1).0)
    }
}

#[cfg(test)]
fn not_running() -> ApiError {
    ApiError::invalid_request("the daemon does not run this conversation")
        .with_param("reason", "unsupported")
}

#[cfg(test)]
#[async_trait]
impl Chats for NoChats {
    async fn open(
        &self,
        _viewer: &PhoneViewer,
        _request: OpenChat,
    ) -> Result<(ChatOpened, Box<dyn ChatFeed>), ApiError> {
        Err(not_running())
    }

    async fn list(&self, _query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        Ok(ChatListPage {
            live: Vec::new(),
            recent: Vec::new(),
            cursor: None,
        })
    }

    async fn items(
        &self,
        _viewer: &PhoneViewer,
        _query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError> {
        Err(not_running())
    }

    async fn item_text(
        &self,
        _viewer: &PhoneViewer,
        _query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError> {
        Err(not_running())
    }

    async fn item(&self, _chat: &ChatRef, _item: &str) -> Option<ChatItem> {
        None
    }

    async fn image(&self, _query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        Err(not_running())
    }

    fn add_image(
        &self,
        _viewer: &PhoneViewer,
        _image: &AddChatImage,
    ) -> Result<ChatImageAdded, ApiError> {
        Err(not_running())
    }

    async fn start(
        &self,
        _viewer: &PhoneViewer,
        _start: StartChat,
    ) -> Result<ChatStarted, ApiError> {
        Err(not_running())
    }

    async fn command(
        &self,
        _viewer: &PhoneViewer,
        _command: ChatCommand,
        _checked: Checked,
    ) -> Result<ChatCommandResult, ApiError> {
        Err(not_running())
    }

    async fn seen(&self, _chat: &ChatRef) -> Result<(), ApiError> {
        Err(not_running())
    }

    async fn current(&self, _chat: &ChatRef) -> Option<ChatState> {
        None
    }

    fn subscribe(&self) -> broadcast::Receiver<ChatChange> {
        self.0.subscribe()
    }
}
