//! A conversation with Antigravity as the service has one: a real host, the daemon's own runner
//! and engine, and an account the test plays. Time passes by itself whenever nothing else does.

use std::collections::{HashMap, VecDeque};
use std::ffi::OsString;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use async_trait::async_trait;
use cm_chat::conversation::{CommandOutcome, ViewerCommand};
use cm_model::{
    ChatEngine, Color, Environment, Instance, InstanceId, Locale, Provider, Resources, Timezone,
};
use cm_proto::chat::{
    Capability, CardAnswer, CardState, ChatAction, ChatCommand, ChatItem, ChatOpened, ChatSnapshot,
    ItemBody, OpenChat, PermissionDecision, PermissionModeId, SendWhen, Timestamp, ViewerKind,
    ViewerRef,
};
use cm_proto::{
    ApiError, BrowserStatus, ChatHostRole, ChatRecoveryState, ErrorCode, ProviderChatLimit,
    ProviderModels, ProviderQuota, ProviderSignIn, ProviderSignInKind, ProviderSignInStep,
    ProviderSignInWay, ProviderSigningIn, ProviderStatus,
};
use cm_store::ProviderConversation;
use tempfile::TempDir;
use tokio::runtime::{Handle, RuntimeFlavor};
use tokio::sync::broadcast;
use tokio::time::{sleep, timeout};

use super::super::{AccountFolder, AgyStarter, Elsewhere, Listing, kept, program};
use super::linux::Linux;
use crate::chat::handle::{RoleOpener, RoleSpec};
use crate::chat::persist::{self, SavedConversation};
use crate::chat::runners::{
    DeliveredImage, LaunchChoice, LaunchStart, Opened, RunnerConfig, RunnerHandle, RunnerStart,
    RunnerStatus, Starter,
};
use crate::chat_host::fixture::{self, HostFixture};
use crate::chat_host::{Host, Owned};
use crate::mcp::agy::opening::{ConversationTools, Given, Opening};
use crate::mcp::session::NoTools;
use crate::providers::accounts::{ProviderAccounts, ProviderNews, Removed};

/// The name the daemon gives a new conversation until `agy` names it.
pub(super) const STAND_IN: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const LOOK_EVERY: Duration = Duration::from_millis(20);

/// An account, with all that its conversations reach.
pub(super) struct Rig {
    pub(super) linux: Linux,
    pub(super) accounts: Arc<Accounts>,
    pub(super) opener: Arc<Opener>,
    pub(super) listed: Arc<Listed>,
    pub(super) terminals: Arc<Terminals>,
    pub(super) tools: Arc<Tools>,
    starter: AgyStarter,
    pub(super) account: InstanceId,
    /// What the daemon keeps of the account.
    folder: Arc<TempDir>,
    /// Dropped with it, which ends [`watch`].
    _watched: mpsc::Sender<()>,
}

/// A host, and the conversation in it.
pub(super) struct Talk {
    fixture: HostFixture,
    pub(super) runner: Arc<RunnerHandle>,
}

impl Rig {
    pub(super) fn new() -> Self {
        let linux = Linux::default();
        let opener = Arc::new(Opener {
            linux: linux.clone(),
            refusals: Mutex::default(),
            failures: Mutex::default(),
            opened: AtomicUsize::default(),
            unshared: Mutex::default(),
        });
        let relays = Arc::clone(&opener) as Arc<dyn RoleOpener>;
        Self::with(linux, opener, relays)
    }

    /// Its relays are opened by `relays`.
    #[cfg(all(target_os = "linux", feature = "fake"))]
    pub(super) fn over(relays: Arc<dyn RoleOpener>) -> Self {
        let Self { linux, opener, .. } = Self::new();
        Self::with(linux, opener, relays)
    }

    fn with(linux: Linux, opener: Arc<Opener>, relays: Arc<dyn RoleOpener>) -> Self {
        let accounts = Arc::new(Accounts::default());
        let listed = Arc::new(Listed::default());
        let terminals = Arc::new(Terminals::default());
        let tools = Arc::new(Tools::default());
        let folder = Arc::new(TempDir::new().unwrap());
        let of_account: AccountFolder = {
            let folder = Arc::clone(&folder);
            Arc::new(move |_| folder.path().to_owned())
        };
        let starter = AgyStarter::new(
            relays,
            Arc::clone(&accounts) as Arc<dyn ProviderAccounts>,
            Arc::clone(&listed) as Arc<dyn Listing>,
            of_account,
            Arc::clone(&terminals) as Arc<dyn Elsewhere>,
            Arc::clone(&tools) as Arc<dyn ConversationTools>,
        );
        Self {
            linux,
            accounts,
            opener,
            listed,
            terminals,
            tools,
            starter,
            account: InstanceId::generate(),
            folder,
            _watched: watch(),
        }
    }

    /// As a sign-out waits (`crate::providers::end_conversations`).
    pub(super) async fn until_none_runs(&self) {
        let environment = Environment {
            timezone: Timezone::utc(),
            locale: Locale::parse(Locale::DEFAULT).unwrap(),
        };
        let account = serde_json::json!({
            "id": self.account, "slot": 1, "name": "Work", "color": Color::Blue,
            "environment": environment, "resources": Resources::DEFAULT, "shareSessions": false,
            "sortOrder": 0, "createdAt": Timestamp::UNIX_EPOCH, "updatedAt": Timestamp::UNIX_EPOCH,
        });
        let account = serde_json::from_value(account).unwrap();
        let provider = Provider::Antigravity;
        self.starter.until_none_runs(&account, provider).await;
    }

    fn host(&self, cwd: Option<&str>) -> HostFixture {
        let mut fixture = fixture::empty();
        let host = Arc::get_mut(&mut fixture.host).expect("nobody else has the host yet");
        host.provider = Provider::Antigravity;
        host.instance = self.account;
        if let Some(cwd) = cwd {
            cwd.clone_into(&mut host.cwd);
        }
        std::fs::create_dir_all(&host.folder).unwrap();
        fixture
    }

    pub(super) fn start(&self, config: RunnerConfig) -> Talk {
        self.start_in(self.host(None), config)
    }

    /// In a folder this computer has and Linux may not.
    pub(super) fn start_at(&self, cwd: &str, config: RunnerConfig) -> Talk {
        self.start_in(self.host(Some(cwd)), config)
    }

    fn start_in(&self, fixture: HostFixture, config: RunnerConfig) -> Talk {
        let start = RunnerStart {
            host: Arc::clone(&fixture.host),
            opener: Arc::clone(&self.starter.0.opener),
            config,
        };
        let runner = RunnerHandle::start_with(start, self.starter.spawn());
        Talk {
            fixture,
            runner: Arc::new(runner.unwrap()),
        }
    }

    /// One that said something, and has nothing to do.
    pub(super) async fn talked(&self) -> Talk {
        let talk = self.start(new());
        talk.say("k1", "hello").await;
        talk.after(1).await;
        talk
    }

    fn folder_of(&self, conversation: &str) -> PathBuf {
        let folder = self.folder.path().join("agy-conversations");
        folder.join(conversation)
    }

    /// What was kept of `conversation`, whole.
    pub(super) fn kept(&self, conversation: &str) -> String {
        let folder = self.folder_of(conversation);
        let read = |name: &str| std::fs::read_to_string(folder.join(name)).unwrap_or_default();
        read("said.jsonl") + &read("past.jsonl")
    }

    /// A picture that is kept with `conversation`.
    pub(super) fn picture(&self, conversation: &str, image: &str) -> Option<Vec<u8>> {
        kept::image(self.folder.path(), conversation, image)
    }

    /// The words of the past of `conversation` that is kept, as [`words`] has them.
    pub(super) fn past(&self, conversation: &str) -> Vec<String> {
        let past = kept::past(self.folder.path(), conversation).unwrap_or_default();
        let items = past.turns.iter().flat_map(|turn| &turn.items);
        items.map(line_of).collect()
    }

    /// The files kept of `conversation`, by their names.
    pub(super) fn files(&self, conversation: &str) -> HashMap<OsString, Vec<u8>> {
        let files = std::fs::read_dir(self.folder_of(conversation))
            .into_iter()
            .flatten();
        let files = files.map(|file| file.unwrap());
        files
            .map(|file| (file.file_name(), std::fs::read(file.path()).unwrap()))
            .collect()
    }

    /// They are as they were when they had these `files`.
    pub(super) fn put_files(&self, conversation: &str, files: HashMap<OsString, Vec<u8>>) {
        let folder = self.folder_of(conversation);
        for name in self.files(conversation).into_keys() {
            std::fs::remove_file(folder.join(name)).unwrap();
        }
        for (name, bytes) in files {
            std::fs::write(folder.join(name), bytes).unwrap();
        }
    }
}

pub(super) fn config(start: LaunchStart) -> RunnerConfig {
    let launch = LaunchChoice {
        provider: Provider::Antigravity,
        mode: Some(PermissionModeId::AcceptEdits),
        ..LaunchChoice::default()
    };
    RunnerConfig::new(start, launch)
}

pub(super) fn new() -> RunnerConfig {
    config(LaunchStart::New {
        session: STAND_IN.to_owned(),
    })
}

/// Opens every relay in the account's Linux.
pub(super) struct Opener {
    linux: Linux,
    /// What the next ones fail with.
    refusals: Mutex<VecDeque<ApiError>>,
    /// The same, but once they are opened: as where Linux cannot be reached.
    failures: Mutex<VecDeque<ApiError>>,
    opened: AtomicUsize,
    /// A folder nothing opens in.
    unshared: Mutex<Option<String>>,
}

impl Opener {
    pub(super) fn refuse_next(&self, error: ApiError) {
        self.refusals.lock().unwrap().push_back(error);
    }

    pub(super) fn fail_next(&self, error: ApiError) {
        self.failures.lock().unwrap().push_back(error);
    }

    /// How many were asked for.
    pub(super) fn opened(&self) -> usize {
        self.opened.load(Ordering::Relaxed)
    }

    /// Nothing opens in `folder` for as long as it is not shared with the account.
    pub(super) fn unshare(&self, folder: Option<&str>) {
        *self.unshared.lock().unwrap() = folder.map(str::to_owned);
    }

    pub(super) fn forget_refusals(&self) {
        self.refusals.lock().unwrap().clear();
    }

    pub(super) fn refusals_left(&self) -> usize {
        self.refusals.lock().unwrap().len()
    }
}

#[async_trait]
impl RoleOpener for Opener {
    async fn open(
        &self,
        host: &Arc<Host>,
        role: ChatHostRole,
        spec: RoleSpec,
    ) -> Result<Owned, ApiError> {
        assert_eq!(role, ChatHostRole::Bridge, "it has no terminal");
        assert!(spec == program::role(), "it runs nothing but the relay");
        assert_eq!(host.view().engine, ChatEngine::Daemon, "see `start_owned`");
        self.opened.fetch_add(1, Ordering::Relaxed);
        if let Some(error) = self.refusals.lock().unwrap().pop_front() {
            return Err(error);
        }
        if let Some(error) = self.failures.lock().unwrap().pop_front() {
            return Ok(fixture::refused_bridge(host, error));
        }
        if self.unshared.lock().unwrap().as_ref() == Some(&host.cwd) {
            let words = "its folder is not shared any more";
            return Err(ApiError::new(ErrorCode::FolderNotShared, words));
        }
        let (owned, inputs) = fixture::owned_bridge(host);
        self.linux.serve(host, &owned, inputs);
        Ok(owned)
    }
}

/// The app's tools, as the test has them.
#[derive(Default)]
pub(super) struct Tools {
    given: Mutex<Given>,
    are_late: AtomicBool,
    heard: Mutex<Vec<String>>,
}

impl Tools {
    pub(super) fn give(&self, given: Given) {
        *self.given.lock().unwrap() = given;
    }

    /// They do not get ready in time.
    pub(super) fn are_late(&self) {
        self.are_late.store(true, Ordering::Relaxed);
    }

    /// Which conversations they were told of, a line each.
    pub(super) fn heard(&self) -> Vec<String> {
        self.heard.lock().unwrap().clone()
    }
}

#[async_trait]
impl ConversationTools for Tools {
    async fn given(&self, opening: Opening<'_>) -> Result<Given, NoTools> {
        let whose = opening.own.map_or("a person's", |_| "the crew's");
        let heard = format!("{} begins, {whose}", opening.session);
        self.heard.lock().unwrap().push(heard);
        if !self.are_late.load(Ordering::Relaxed) {
            return Ok(self.given.lock().unwrap().clone());
        }
        match opening.own {
            Some(_) => Err(NoTools),
            None => Ok(Given {
                lacks_tools: true,
                ..Given::default()
            }),
        }
    }

    fn named(&self, _: InstanceId, stand_in: &str, session: &str) {
        let heard = format!("{stand_in} is {session}");
        self.heard.lock().unwrap().push(heard);
    }
}

/// Where conversations are written down.
#[derive(Default)]
pub(super) struct Listed(Mutex<Vec<ProviderConversation>>);

impl Listed {
    pub(super) fn all(&self) -> Vec<ProviderConversation> {
        self.0.lock().unwrap().clone()
    }
}

#[async_trait]
impl Listing for Listed {
    async fn note(&self, _: InstanceId, noted: ProviderConversation) -> Result<(), ApiError> {
        self.0.lock().unwrap().push(noted);
        Ok(())
    }
}

/// The conversations that are open in a terminal.
#[derive(Default)]
pub(super) struct Terminals(Mutex<Vec<String>>);

impl Terminals {
    pub(super) fn have(&self, conversations: &[&str]) {
        *self.0.lock().unwrap() = conversations.iter().map(ToString::to_string).collect();
    }
}

#[async_trait]
impl Elsewhere for Terminals {
    async fn refuse(&self, _: InstanceId, conversation: &str) -> Result<(), ApiError> {
        if self.0.lock().unwrap().iter().any(|one| one == conversation) {
            let words = "it is open in a terminal";
            return Err(ApiError::new(ErrorCode::ConversationInUse, words));
        }
        Ok(())
    }
}

/// The account's Antigravity, ready unless a test says why not.
pub(super) struct Accounts {
    unready: Mutex<Option<ApiError>>,
    limit: AtomicU64,
    is_down: AtomicBool,
    sign_ins: AtomicU64,
    sign_in: Mutex<ProviderSignIn>,
    signing_in: Mutex<Option<ProviderSigningIn>>,
    sign_outs: AtomicUsize,
    quota_needed: AtomicUsize,
    heard: Mutex<Vec<ProviderNews>>,
    changes: broadcast::Sender<InstanceId>,
}

impl Default for Accounts {
    fn default() -> Self {
        Self {
            unready: Mutex::default(),
            limit: AtomicU64::new(2),
            is_down: AtomicBool::default(),
            sign_ins: AtomicU64::default(),
            sign_in: Mutex::new(ProviderSignIn::Unread),
            signing_in: Mutex::default(),
            sign_outs: AtomicUsize::default(),
            quota_needed: AtomicUsize::default(),
            heard: Mutex::default(),
            changes: broadcast::channel(4).0,
        }
    }
}

impl Accounts {
    pub(super) fn are_unready(&self, error: Option<ApiError>) {
        *self.unready.lock().unwrap() = error;
    }

    pub(super) fn have_limit(&self, limit: u64) {
        self.limit.store(limit, Ordering::Relaxed);
    }

    /// Somebody stopped Linux.
    pub(super) fn go_down(&self) {
        self.is_down.store(true, Ordering::Relaxed);
    }

    /// Somebody else is signed in now.
    pub(super) fn sign_in_anew(&self, account: InstanceId) {
        self.sign_ins.fetch_add(1, Ordering::Relaxed);
        let _ = self.changes.send(account);
    }

    pub(super) fn are_signed_in(&self, account: InstanceId, sign_in: ProviderSignIn) {
        *self.sign_in.lock().unwrap() = sign_in;
        self.sign_in_anew(account);
    }

    /// The person has the page of a sign-in open, or it is over.
    pub(super) fn show_sign_in(&self, account: InstanceId, is_open: bool) {
        *self.signing_in.lock().unwrap() = is_open.then_some(ProviderSigningIn {
            way: ProviderSignInKind::Browser,
            step: ProviderSignInStep::Waiting,
            started_at: Timestamp::UNIX_EPOCH,
        });
        let _ = self.changes.send(account);
    }

    /// How often this app signed out by itself.
    pub(super) fn sign_outs(&self) -> usize {
        self.sign_outs.load(Ordering::Relaxed)
    }

    pub(super) fn quota_needed(&self) -> usize {
        self.quota_needed.load(Ordering::Relaxed)
    }

    pub(super) fn have_heard(&self) -> Vec<ProviderNews> {
        self.heard.lock().unwrap().clone()
    }
}

#[async_trait]
impl ProviderAccounts for Accounts {
    fn status(&self, _: InstanceId) -> Option<ProviderStatus> {
        let limit = u32::try_from(self.limit.load(Ordering::Relaxed)).unwrap();
        Some(ProviderStatus {
            sign_in: self.sign_in.lock().unwrap().clone(),
            signing_in: self.signing_in.lock().unwrap().clone(),
            chat_limit: Some(ProviderChatLimit { limit, usual: 2 }),
            ..ProviderStatus::unread(Provider::Antigravity)
        })
    }

    fn models(&self, account: InstanceId) -> ProviderModels {
        ProviderModels {
            instance: account,
            provider: Provider::Antigravity,
            models: Vec::new(),
            default_model: None,
            read_at: None,
        }
    }

    fn quota(&self, _: InstanceId) -> Option<ProviderQuota> {
        None
    }

    fn is_up(&self, _: InstanceId) -> bool {
        !self.is_down.load(Ordering::Relaxed)
    }

    fn sign_ins(&self, _: InstanceId) -> u64 {
        self.sign_ins.load(Ordering::Relaxed)
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    async fn ready(&self, _: InstanceId) -> Result<(), ApiError> {
        let unready = self.unready.lock().unwrap().clone();
        unready.map_or(Ok(()), Err)
    }

    fn need_quota(&self, _: InstanceId) {
        self.quota_needed.fetch_add(1, Ordering::Relaxed);
    }

    fn heard(&self, _: InstanceId, news: ProviderNews) {
        self.heard.lock().unwrap().push(news);
    }

    async fn sign_in(
        &self,
        _: &Instance,
        _: ProviderSignInWay,
    ) -> Result<ProviderStatus, ApiError> {
        panic!("no conversation signs in")
    }

    async fn open_sign_in_page(&self, _: &Instance) -> Result<BrowserStatus, ApiError> {
        panic!("no conversation signs in")
    }

    async fn submit_code(&self, _: &Instance, _: String) -> Result<ProviderStatus, ApiError> {
        panic!("no conversation signs in")
    }

    async fn cancel_sign_in(&self, _: &Instance) -> Result<(), ApiError> {
        panic!("no conversation signs in")
    }

    async fn sign_out(&self, account: &Instance) -> Result<ProviderStatus, ApiError> {
        self.sign_outs.fetch_add(1, Ordering::Relaxed);
        self.are_signed_in(account.id, ProviderSignIn::SignedOut);
        Ok(self.status(account.id).unwrap())
    }

    async fn refresh(&self, _: &Instance) -> Result<ProviderStatus, ApiError> {
        panic!("no conversation asks for that")
    }

    async fn try_again(&self, _: &Instance) -> Result<ProviderStatus, ApiError> {
        panic!("only the person says that")
    }

    async fn set_chat_limit(
        &self,
        _: &Instance,
        _: Option<u32>,
    ) -> Result<ProviderStatus, ApiError> {
        panic!("only the person sets it")
    }

    async fn add(&self, _: InstanceId) -> Result<Instance, ApiError> {
        panic!("only the person adds one")
    }

    async fn remove(&self, _: &Instance, _: bool) -> Result<Removed, ApiError> {
        panic!("only the person removes one")
    }
}

impl Talk {
    pub(super) fn host(&self) -> &Arc<Host> {
        &self.fixture.host
    }

    pub(super) fn now(&self) -> RunnerStatus {
        self.runner.status().borrow().clone()
    }

    pub(super) async fn until(&self, is_so: impl FnMut(&RunnerStatus) -> bool) -> RunnerStatus {
        let mut status = self.runner.status();
        let came = timeout(patience(), status.wait_for(is_so)).await;
        match came.map(|came| came.map(|status| status.clone())) {
            Ok(Ok(status)) => status,
            _ => panic!("it never came to that: {:?}", self.now()),
        }
    }

    pub(super) async fn is_open(&self) -> RunnerStatus {
        self.until(|status| status.is_linked).await
    }

    pub(super) async fn snapshot(&self) -> ChatSnapshot {
        let request = OpenChat {
            chat: self.now().chat,
            epoch: None,
            after: None,
        };
        let opened: Opened = self.runner.open(request).await.unwrap();
        match opened.opened {
            ChatOpened::Snapshot(snapshot) => *snapshot,
            other => panic!("not a snapshot: {other:?}"),
        }
    }

    /// What `find` finds in the conversation, once it is there.
    pub(super) async fn shows<T>(&self, find: impl Fn(&ChatSnapshot) -> Option<T>) -> T {
        let seen = async {
            loop {
                if let Some(found) = find(&self.snapshot().await) {
                    return found;
                }
                sleep(LOOK_EVERY).await;
            }
        };
        match timeout(patience(), seen).await {
            Ok(found) => found,
            Err(_) => panic!("it never showed that: {:#?}", words(&self.snapshot().await)),
        }
    }

    /// The conversation's words, once `line` is among them.
    pub(super) async fn has(&self, line: &str) -> Vec<String> {
        self.shows(|chat| Some(words(chat)).filter(|words| words.iter().any(|own| own == line)))
            .await
    }

    /// The conversation's words, once so many of its turns are over.
    pub(super) async fn after(&self, turns: usize) -> Vec<String> {
        let is_end = |item: &&ChatItem| matches!(item.body, ItemBody::TurnEnd { .. });
        self.shows(|chat| (chat.items.iter().filter(is_end).count() == turns).then(|| words(chat)))
            .await
    }

    pub(super) async fn act(
        &self,
        key: &str,
        action: ChatAction,
        images: Vec<DeliveredImage>,
    ) -> CommandOutcome {
        let command = ViewerCommand {
            viewer: ViewerRef {
                id: "window-1".to_owned(),
                name: None,
            },
            kind: ViewerKind::Desktop,
            is_persons: true,
            capabilities: [Capability::V1, Capability::DESKTOP].concat(),
            command: ChatCommand {
                chat: self.now().chat,
                key: key.to_owned(),
                action,
                viewer: None,
            },
            images: images.iter().map(|image| image.image.clone()).collect(),
            checked: None,
        };
        self.runner.command(command, images).await.unwrap()
    }

    pub(super) async fn say(&self, key: &str, text: &str) {
        self.say_with(key, text, Vec::new()).await;
    }

    pub(super) async fn say_with(&self, key: &str, text: &str, images: Vec<DeliveredImage>) {
        let action = ChatAction::Send {
            text: text.to_owned(),
            images: images.iter().map(|image| image.image.id.clone()).collect(),
            when: SendWhen::Queue,
        };
        let outcome = self.act(key, action, images).await;
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    pub(super) async fn stop(&self, key: &str) {
        let outcome = self.act(key, ChatAction::Stop, Vec::new()).await;
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    /// Whether the app says that what was said here waits for a place.
    pub(super) fn waits_for_place(&self) -> bool {
        let recovery = self.host().view().recovery;
        recovery.is_some_and(|recovery| recovery.state == ChatRecoveryState::WaitingForPlace)
    }

    /// Answers the card that waits, once there is one.
    pub(super) async fn decide(&self, key: &str, decision: PermissionDecision, note: Option<&str>) {
        let pending = |item: &ChatItem| match &item.body {
            ItemBody::Card(card) => (card.state == CardState::Pending).then(|| item.id.clone()),
            _ => None,
        };
        let card = self.shows(|chat| chat.items.iter().find_map(pending)).await;
        let answer = CardAnswer::Permission {
            decision,
            option: None,
            note: note.map(str::to_owned),
        };
        let action = ChatAction::Answer { card, answer };
        let outcome = self.act(key, action, Vec::new()).await;
        assert!(outcome.is_ok(), "{outcome:?}");
    }

    /// What `conversation.json` says once `is_so` holds of it.
    pub(super) async fn saved(
        &self,
        is_so: impl Fn(&SavedConversation) -> bool,
    ) -> SavedConversation {
        let folder = self.host().folder.clone();
        let seen = async {
            loop {
                if let Some(saved) = persist::load(&folder).filter(&is_so) {
                    return saved;
                }
                sleep(LOOK_EVERY).await;
            }
        };
        timeout(patience(), seen)
            .await
            .expect("it was never kept so")
    }
}

/// What a viewer sees, a line an item.
pub(super) fn words(chat: &ChatSnapshot) -> Vec<String> {
    chat.items.iter().map(line_of).collect()
}

fn line_of(item: &ChatItem) -> String {
    match &item.body {
        ItemBody::User { text, images, .. } if images.is_empty() => format!("person: {text}"),
        ItemBody::User { text, images, .. } => format!("person: {text} (+{})", images.len()),
        ItemBody::Assistant {
            text, is_streaming, ..
        } => {
            let more = if *is_streaming { "…" } else { "" };
            format!("agy: {text}{more}")
        }
        ItemBody::Tool(call) => format!("{}: {:?}", call.name, call.state),
        ItemBody::Card(card) => match &card.state {
            CardState::Pending => "asks".to_owned(),
            CardState::Answered {
                answer: CardAnswer::Permission { decision, .. },
                ..
            } => format!("asked: {decision:?}"),
            other => format!("card: {other:?}"),
        },
        ItemBody::TurnEnd { reason, .. } => format!("end: {reason:?}"),
        ItemBody::Notice { code, .. } => format!("notice: {code}"),
        other => format!("{other:?}"),
    }
}

/// Where something always finds something to do, a clock that runs ahead by itself stands still, and
/// the test would go on for ever: this says which one it is.
fn watch() -> mpsc::Sender<()> {
    let (test, over) = mpsc::channel();
    let name = std::thread::current().name().map(str::to_owned);
    std::thread::spawn(move || {
        if over.recv_timeout(Duration::from_secs(180)) == Err(mpsc::RecvTimeoutError::Timeout) {
            let words = format!("\n{} does not end\n", name.unwrap_or_default());
            let _ = std::io::stderr().write_all(words.as_bytes());
            std::process::abort();
        }
    });
    test
}

/// Longer than anything a test waits for: most have a clock of their own, which runs ahead while
/// nothing happens. Those over the real relay have the real one.
pub(super) fn patience() -> Duration {
    Duration::from_secs(match Handle::current().runtime_flavor() {
        RuntimeFlavor::CurrentThread => 600,
        _ => 60,
    })
}

/// Waits for what is not the conversation's to say.
pub(super) async fn comes_to(is_so: impl Fn() -> bool) {
    let seen = async {
        while !is_so() {
            sleep(LOOK_EVERY).await;
        }
    };
    timeout(patience(), seen)
        .await
        .expect("it never came to that");
}
