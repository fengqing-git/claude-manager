//! A chat service and a computer in memory, scripted by the tests: conversations as they stand,
//! what each call answers, and a record of every call that reached them.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use cm_chat_proto::limits::{ITEM_TEXT_PAGE_BYTES, cut_bytes};
use cm_chat_proto::{
    AddChatImage, ChatAction, ChatCommand, ChatCommandResult, ChatControls, ChatEvent,
    ChatEventBody, ChatImage, ChatImageAdded, ChatImageChunk, ChatImageQuery, ChatItem,
    ChatItemsPage, ChatItemsQuery, ChatListEntry, ChatListPage, ChatListQuery, ChatOpened, ChatRef,
    ChatSnapshot, ChatStarted, ChatStatus, ConversationState, ImageType, InstanceId, ItemTextPage,
    ItemTextQuery, ModelChoice, OpenChat, PermissionModeId, StartChat, Timestamp,
};
use cm_proto::ApiError;
use cm_remote::api::{Account, AccountOptions, AccountState, ComputerEvent};
use tokio::sync::{broadcast, mpsc};

use crate::remote::api::{
    CARD_CHANGED, ChatChange, ChatFeed, ChatPush, ChatState, Chats, Checked, MODE_CHANGED, Machine,
    OfferedFolder, PhoneViewer,
};

pub(crate) fn account() -> InstanceId {
    InstanceId::from(uuid::Uuid::from_bytes([0xa1; 16]))
}
pub(crate) const SESSION: &str = "33333333-2222-4333-8444-555555555555";

pub(crate) fn chat() -> ChatRef {
    ChatRef {
        instance: account(),
        session: SESSION.to_owned(),
    }
}

/// A live conversation in `mode`, offering every mode and two models.
pub(crate) fn live(mode: PermissionModeId) -> ChatState {
    ChatState {
        title: "Fix login".to_owned(),
        status: ChatStatus {
            state: ConversationState::Idle,
            need: None,
            is_live: true,
            turn_started_at: None,
            turn_tokens: 0,
            cannot_send: None,
            cannot_resume: None,
            is_unseen: false,
            engine_block: None,
        },
        controls: ChatControls {
            mode: Some(mode),
            modes: vec![
                PermissionModeId::Default,
                PermissionModeId::AcceptEdits,
                PermissionModeId::Plan,
                PermissionModeId::Auto,
                PermissionModeId::Bypass,
            ],
            model: Some("sonnet".to_owned()),
            models: ["sonnet", "opus"]
                .into_iter()
                .map(|id| ModelChoice {
                    id: id.to_owned(),
                    label: id.to_owned(),
                    description: None,
                })
                .collect(),
            ..ChatControls::default()
        },
        cards: Vec::new(),
        settled: Vec::new(),
        queued: Vec::new(),
        last_line: None,
    }
}

pub(crate) fn entry(state: ConversationState, is_unseen: bool) -> ChatListEntry {
    ChatListEntry {
        chat: chat(),
        title: "Fix login".to_owned(),
        project: "app".to_owned(),
        worktree: None,
        updated_at: Timestamp::UNIX_EPOCH,
        state,
        need: None,
        is_unseen,
        is_linux_only: false,
        parent: None,
        is_headless: false,
        previous: Vec::new(),
    }
}

#[derive(Default)]
struct State {
    current: HashMap<ChatRef, ChatState>,
    /// What `current` gives before the state set, oldest first: what a check reads while the
    /// conversation moves on under it.
    stale: VecDeque<ChatState>,
    calls: Vec<&'static str>,
    commands: Vec<(PhoneViewer, ChatCommand)>,
    checked: Vec<Checked>,
    starts: Vec<StartChat>,
    feeds: Vec<mpsc::UnboundedSender<ChatPush>>,
    /// What the conversation holds, as a service that redacts nothing would give it.
    items: Vec<ChatItem>,
    /// Items' whole texts; an item without one has a long run of `t`.
    texts: HashMap<String, String>,
    /// What the next commands answer, oldest first; `done` once none are left.
    results: VecDeque<ChatCommandResult>,
    /// Conversations of 協作's.
    crews: HashSet<ChatRef>,
    are_crews_unknown: bool,
}

pub(crate) struct FakeChats {
    state: Mutex<State>,
    changes: broadcast::Sender<ChatChange>,
}

impl Default for FakeChats {
    fn default() -> Self {
        Self {
            state: Mutex::default(),
            changes: broadcast::channel(64).0,
        }
    }
}

impl FakeChats {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set(&self, chat: ChatRef, state: ChatState) {
        self.state().current.insert(chat, state);
    }

    /// `current` gives `state` once before what was set: the conversation has moved on since.
    pub(crate) fn stale_first(&self, state: ChatState) {
        self.state().stale.push_back(state);
    }

    /// The items the conversation holds, whole: in its snapshot, its pages, its events after a
    /// gap and its memory.
    pub(crate) fn hold(&self, items: Vec<ChatItem>) {
        self.state().items = items;
    }

    /// `chat.itemText` of `item` gives `text`, in pages as the service cuts them.
    pub(crate) fn hold_text(&self, item: &str, text: String) {
        self.state().texts.insert(item.to_owned(), text);
    }

    pub(crate) fn answer_next(&self, result: ChatCommandResult) {
        self.state().results.push_back(result);
    }

    /// What each command was checked against, in order.
    pub(crate) fn checked(&self) -> Vec<Checked> {
        self.state().checked.clone()
    }

    pub(crate) fn tell(&self, change: ChatChange) {
        let _ = self.changes.send(change);
    }

    /// The conversation is one of 協作's.
    pub(crate) fn give_to_crew(&self, chat: ChatRef) {
        self.state().crews.insert(chat);
    }

    /// The daemon starts: which are 協作's cannot be told, or can again.
    pub(crate) fn crews_unknown(&self, are_unknown: bool) {
        self.state().are_crews_unknown = are_unknown;
    }

    /// Every method that reached the service, in order.
    pub(crate) fn calls(&self) -> Vec<&'static str> {
        self.state().calls.clone()
    }

    pub(crate) fn commands(&self) -> Vec<(PhoneViewer, ChatCommand)> {
        self.state().commands.clone()
    }

    pub(crate) fn starts(&self) -> Vec<StartChat> {
        self.state().starts.clone()
    }

    /// Pushes to every open feed.
    pub(crate) fn push(&self, push: &ChatPush) {
        self.state()
            .feeds
            .retain(|feed| feed.send(push.clone()).is_ok());
    }

    pub(crate) fn open_feeds(&self) -> usize {
        let mut state = self.state();
        state.feeds.retain(|feed| !feed.is_closed());
        state.feeds.len()
    }

    fn called(&self, method: &'static str) {
        self.state().calls.push(method);
    }
}

struct Feed(mpsc::UnboundedReceiver<ChatPush>);

#[async_trait]
impl ChatFeed for Feed {
    async fn next(&mut self) -> Option<ChatPush> {
        self.0.recv().await
    }
}

#[async_trait]
impl Chats for FakeChats {
    fn is_crews(&self, chat: &ChatRef) -> bool {
        self.state().crews.contains(chat)
    }

    fn are_crews_known(&self) -> bool {
        !self.state().are_crews_unknown
    }

    async fn open(
        &self,
        _viewer: &PhoneViewer,
        request: OpenChat,
    ) -> Result<(ChatOpened, Box<dyn ChatFeed>), ApiError> {
        self.called("open");
        let (sender, receiver) = mpsc::unbounded_channel();
        self.state().feeds.push(sender);
        let items = self.state().items.clone();
        if request.after.is_some() {
            let events = items
                .into_iter()
                .zip(1..)
                .map(|(item, seq)| ChatEvent {
                    seq,
                    at: Timestamp::UNIX_EPOCH,
                    body: ChatEventBody::ItemAdded { item },
                })
                .collect::<Vec<_>>();
            let next = events.len() as u64 + 1;
            let opened = ChatOpened::Events {
                events,
                next,
                has_later: false,
            };
            return Ok((opened, Box::new(Feed(receiver))));
        }
        let snapshot = ChatSnapshot {
            chat: request.chat,
            epoch: "e1".to_owned(),
            next: 1,
            title: "Fix login".to_owned(),
            cwd: "/Users/me/app".to_owned(),
            status: live(PermissionModeId::Default).status,
            controls: ChatControls::default(),
            queue: Vec::new(),
            items,
            earlier: None,
        };
        Ok((
            ChatOpened::Snapshot(Box::new(snapshot)),
            Box::new(Feed(receiver)),
        ))
    }

    async fn list(&self, _query: ChatListQuery) -> Result<ChatListPage, ApiError> {
        self.called("list");
        Ok(ChatListPage {
            live: vec![entry(ConversationState::Idle, false)],
            recent: Vec::new(),
            cursor: None,
        })
    }

    async fn items(
        &self,
        _viewer: &PhoneViewer,
        _query: ChatItemsQuery,
    ) -> Result<ChatItemsPage, ApiError> {
        self.called("items");
        Ok(ChatItemsPage {
            items: self.state().items.clone(),
            earlier: None,
        })
    }

    async fn item_text(
        &self,
        _viewer: &PhoneViewer,
        query: ItemTextQuery,
    ) -> Result<ItemTextPage, ApiError> {
        self.called("itemText");
        if let Some(text) = self.state().texts.get(&query.item) {
            let start = usize::try_from(query.offset).unwrap_or(0).min(text.len());
            let piece = cut_bytes(&text[start..], ITEM_TEXT_PAGE_BYTES);
            let end = start + piece.len();
            return Ok(ItemTextPage {
                text: piece.to_owned(),
                next: (end < text.len()).then(|| u32::try_from(end).unwrap_or(u32::MAX)),
            });
        }
        let text = "t".repeat(200 * 1024);
        Ok(ItemTextPage {
            text: text[usize::try_from(query.offset).unwrap_or(0).min(text.len())..].to_owned(),
            next: None,
        })
    }

    async fn item(&self, _chat: &ChatRef, item: &str) -> Option<ChatItem> {
        self.state()
            .items
            .iter()
            .find(|held| held.id == item)
            .cloned()
    }

    async fn image(&self, _query: ChatImageQuery) -> Result<ChatImageChunk, ApiError> {
        self.called("image");
        Err(ApiError::not_found("image", "?"))
    }

    fn add_image(
        &self,
        _viewer: &PhoneViewer,
        image: &AddChatImage,
    ) -> Result<ChatImageAdded, ApiError> {
        self.called("addImage");
        Ok(ChatImageAdded {
            id: "img-1".to_owned(),
            image: ChatImage {
                id: "img-1".to_owned(),
                media_type: ImageType::Png,
                bytes: u32::try_from(image.data.len()).unwrap_or(0),
                thumbnail: None,
            },
            next: None,
        })
    }

    async fn start(
        &self,
        _viewer: &PhoneViewer,
        start: StartChat,
    ) -> Result<ChatStarted, ApiError> {
        self.called("start");
        self.state().starts.push(start);
        Ok(ChatStarted {
            chat: chat(),
            host: None,
        })
    }

    /// As the engine does, carried out only while the conversation, as it was set, stands as
    /// the check saw it.
    async fn command(
        &self,
        viewer: &PhoneViewer,
        command: ChatCommand,
        checked: Checked,
    ) -> Result<ChatCommandResult, ApiError> {
        self.called("command");
        let mut state = self.state();
        state.checked.push(checked.clone());
        let now = state.current.get(&command.chat);
        let controls = now.map(|now| &now.controls);
        let mode = controls.and_then(|controls| controls.mode);
        let switching_to = controls
            .and_then(|controls| controls.switching.as_ref())
            .and_then(|switching| switching.mode);
        if (mode, switching_to) != (checked.mode, checked.switching_to) {
            return Err(ApiError::invalid_request("moved").with_param("reason", MODE_CHANGED));
        }
        if let (ChatAction::Answer { card, .. }, Some(expected)) = (&command.action, &checked.card)
            && now
                .and_then(|now| now.waiting(card))
                .is_some_and(|waiting| waiting.card.ask != *expected)
        {
            return Err(ApiError::invalid_request("moved").with_param("reason", CARD_CHANGED));
        }
        state.commands.push((viewer.clone(), command));
        Ok(state.results.pop_front().unwrap_or(ChatCommandResult::Done))
    }

    async fn seen(&self, _chat: &ChatRef) -> Result<(), ApiError> {
        self.called("seen");
        Ok(())
    }

    async fn current(&self, chat: &ChatRef) -> Option<ChatState> {
        let mut state = self.state();
        if let Some(stale) = state.stale.pop_front() {
            return Some(stale);
        }
        state.current.get(chat).cloned()
    }

    fn subscribe(&self) -> broadcast::Receiver<ChatChange> {
        self.changes.subscribe()
    }
}

/// One account, `Work`, with two folders.
pub(crate) struct FakeMachine {
    changes: broadcast::Sender<ComputerEvent>,
    started: Mutex<u32>,
    default_mode: Mutex<Option<PermissionModeId>>,
}

impl Default for FakeMachine {
    fn default() -> Self {
        Self {
            changes: broadcast::channel(16).0,
            started: Mutex::new(0),
            default_mode: Mutex::new(None),
        }
    }
}

impl FakeMachine {
    /// The mode the account's new conversations start in when they name none.
    pub(crate) fn set_default_mode(&self, mode: Option<PermissionModeId>) {
        *self
            .default_mode
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = mode;
    }

    pub(crate) fn starts(&self) -> u32 {
        *self.started.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn tell(&self, event: ComputerEvent) {
        let _ = self.changes.send(event);
    }
}

fn work(state: AccountState) -> Account {
    Account {
        id: account(),
        name: "Work".to_owned(),
        color_index: 2,
        state,
        is_startable: true,
        avatar: None,
        chat_start_blocked: None,
    }
}

#[async_trait]
impl Machine for FakeMachine {
    fn name(&self) -> String {
        "Studio".to_owned()
    }

    async fn accounts(&self) -> Result<Vec<Account>, ApiError> {
        Ok(vec![work(AccountState::Running)])
    }

    fn account_name(&self, account: InstanceId) -> Option<String> {
        (account == self::account()).then(|| "Work".to_owned())
    }

    fn has_account(&self, account: InstanceId) -> Option<bool> {
        Some(account == self::account())
    }

    async fn start_account(&self, account: InstanceId) -> Result<Account, ApiError> {
        if account != self::account() {
            return Err(ApiError::not_found("account", "?"));
        }
        *self.started.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        Ok(work(AccountState::Starting { percent: None }))
    }

    async fn folders(&self, _account: InstanceId) -> Result<Vec<OfferedFolder>, ApiError> {
        Ok(vec![
            OfferedFolder {
                id: "f-app".to_owned(),
                name: "app".to_owned(),
                location: "~/Developer/app".to_owned(),
                is_read_only: false,
                path: "/Users/me/Developer/app".to_owned(),
                is_account_folder: false,
            },
            OfferedFolder {
                id: "f-docs".to_owned(),
                name: "docs".to_owned(),
                location: "~/docs".to_owned(),
                is_read_only: true,
                path: "/Users/me/docs".to_owned(),
                is_account_folder: false,
            },
        ])
    }

    fn options(&self, _account: InstanceId) -> AccountOptions {
        let mut options = crate::remote::api::options::cli_modes();
        options.mode = *self
            .default_mode
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        options.models = ["sonnet", "opus"]
            .into_iter()
            .map(|id| ModelChoice {
                id: id.to_owned(),
                label: id.to_owned(),
                description: None,
            })
            .collect();
        options
    }

    async fn avatar(
        &self,
        account: InstanceId,
    ) -> Result<Option<crate::avatar::phone::Small>, ApiError> {
        if account != self::account() {
            return Err(ApiError::not_found("account", "?"));
        }
        Ok(None)
    }

    fn changes(&self) -> broadcast::Receiver<ComputerEvent> {
        self.changes.subscribe()
    }
}
