//! How a runner begins: the host is taken for the daemon's engine (again, for a rebuild), the
//! conversation made from the start it was given and what was kept of it (a new one and a fork
//! under a name of the daemon's until `agy` names them), and the task spawned with its first
//! events.

use std::collections::VecDeque;
use std::sync::Arc;

use cm_chat::agy::{AgyConfig, AgyConversation, AgyStart};
use cm_proto::ApiError;
use cm_proto::chat::{ChatRef, Timestamp};
use tokio::sync::{broadcast, mpsc, watch};

use super::Around;
use super::ask::Asking;
use super::kept::{self, Keeper};
use super::link::Link;
use super::listed::Title;
use super::runner::AgyRunner;
use super::saying::Saying;
use super::settings;
use crate::chat::effects::images::SendImages;
use crate::chat::handle::{RunnerStart, RunnerStatus};
use crate::chat::launch::random_hex;
use crate::chat::persist::Persister;
use crate::chat::recovery::Recovery;
use crate::chat::runner::config::{LaunchStart, RunnerConfig};
use crate::chat::runner::timers::Timers;
use crate::chat::runner::{Counters, EVENT_DEPTH, Generation, INBOX_DEPTH};
use crate::chat::worktree_paths::guest_folder;
use crate::chat_host::HostHold;

/// Starts a runner; one that follows another keeps the status its viewers already watch.
pub(super) fn spawn(
    start: RunnerStart,
    around: Arc<Around>,
    recovery: Arc<Recovery>,
    hold: Option<HostHold>,
    status: Option<Arc<watch::Sender<RunnerStatus>>>,
) -> Result<Generation, ApiError> {
    let RunnerStart { host, config, .. } = start;
    let session = config.start.session().to_ascii_lowercase();
    if !cm_proto::chat::is_session_id(&session) {
        return Err(ApiError::invalid_request("not a session id"));
    }
    let chat = ChatRef {
        instance: cm_proto::chat::InstanceId::from(host.instance.as_uuid()),
        session: name_of(&config, &session),
    };
    match &config.rebuild {
        Some(_) => host.adopt_again(chat.clone())?,
        None => host.adopt(chat.clone())?,
    }
    // One taken up before anything was heard in it may go by the name `agy` gave it.
    let is_stand_in = match &config.start {
        LaunchStart::New { .. } => chat.session == session,
        LaunchStart::Fork { .. } => true,
        LaunchStart::Resume { .. } => false,
    };
    let account = (around.folder)(host.instance);
    let begun_from = match &config.start {
        LaunchStart::New { .. } => config.named.as_deref(),
        LaunchStart::Resume { .. } | LaunchStart::Fork { .. } => Some(session.as_str()),
    };
    let known = begun_from.map(|from| kept::known(&account, from));
    let known = known.unwrap_or_default();
    let folder = guest_folder(&host.cwd);
    // Without a name in Linux nothing is opened, so this computer's never goes there.
    let cwd = known.cwd.clone().or_else(|| folder.clone());
    let (conversation, first) = AgyConversation::new(
        Timestamp::now(),
        AgyConfig {
            chat: chat.clone(),
            epoch: random_hex(8),
            cwd: cwd.unwrap_or_else(|| host.cwd.clone()),
            title: config.title.clone(),
            start: agy_start(&config, session.clone()),
            mode: config.launch.mode,
            model: config.launch.model.clone(),
            effort: config.launch.effort.clone(),
            person: config
                .owned
                .as_ref()
                .map_or_else(Default::default, |owned| owned.person),
            models: around.accounts.models(host.instance).models,
            // Each program is given those there are by then.
            servers: Vec::new(),
            eager_servers: Vec::new(),
            instructions: settings::instructions(&config),
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            said: known.said.clone(),
        },
    );
    let given = known.said.iter().filter(|said| !said.is_unheard);
    let given = given.flat_map(|said| said.keys.clone()).collect();
    let kept = Keeper::new(account, begun_from.filter(|_| !is_stand_in), known);
    let kept = match &config.start {
        LaunchStart::Fork { session } => kept.made_from(session),
        LaunchStart::New { .. } | LaunchStart::Resume { .. } => kept,
    };
    let chain: Vec<ChatRef> = config
        .chain
        .iter()
        .map(|session| ChatRef {
            instance: chat.instance,
            session: session.clone(),
        })
        .collect();
    let shown_status = conversation.snapshot().status;
    let first_status = RunnerStatus {
        host: host.id.clone(),
        is_linked: false,
        stuck: None,
        asks_whose: false,
        last_words: None,
        is_compacting: false,
        is_relaunching: false,
        is_cleared: false,
        chat: chat.clone(),
        chain: chain.clone(),
        epoch: conversation.log().epoch().to_owned(),
        status: shown_status.clone(),
        but_for_own_card: None,
        title: config.title.clone(),
        cwd: host.cwd.clone(),
        worktree: None,
        parent: config.parent.clone(),
        origin: config.start.origin().map(str::to_owned),
        is_resumed: config.start.is_resumed(),
        is_unseen: config.is_unseen,
        ended: None,
        running: config.launch.clone(),
        refused: None,
        kept: None,
        tasks: conversation.running_tasks(),
        updated_at: Timestamp::now(),
    };
    let status = match status {
        Some(status) => {
            status.send_replace(first_status);
            status
        }
        None => Arc::new(watch::Sender::new(first_status)),
    };
    let (inbox, messages) = mpsc::channel(INBOX_DEPTH);
    let (events, _) = broadcast::channel(EVENT_DEPTH);
    let (persister, flushed) = Persister::start(Arc::clone(&host));
    let runner = AgyRunner {
        tap: host.tap.subscribe(),
        seat: Some(host.seat_runner()),
        hold,
        working: None,
        link: Link::default(),
        opening: None,
        open_at: None,
        place: None,
        ending_until: None,
        leaving: None,
        is_followed: false,
        is_linked: false,
        is_in_worktree: false,
        is_passed_on: false,
        is_turned_away: false,
        is_sign_in_doubted: false,
        lacks_tools: false,
        timers: Timers::default(),
        asking: Asking::new(&random_hex(4)),
        unasked: Vec::new(),
        given,
        images: SendImages::default(),
        kept,
        saying: Saying::default(),
        known_as: chat,
        is_stand_in,
        chain,
        title: Title::default(),
        shown_status,
        mode: config.launch.mode,
        picked_model: config.launch.model.clone(),
        effort: config.launch.effort.clone(),
        ended: None,
        refused: None,
        switch_waiters: Vec::new(),
        desktop_shown: None,
        tasks_shown: None,
        account_changes: Some(around.accounts.changes()),
        persisted: None,
        persister,
        events,
        status: Arc::clone(&status),
        pending: VecDeque::new(),
        counters: Counters::default(),
        is_account_told: false,
        is_closing: false,
        is_leaving: false,
        last_words: None,
        gives_way: false,
        is_close_asked: false,
        closers: Vec::new(),
        is_done: false,
        exit: None,
        recovery,
        host,
        folder,
        around,
        conversation,
        config,
    };
    let task = tokio::spawn(runner.run(messages, first));
    Ok(Generation {
        inbox,
        status,
        task,
        flushed,
    })
}

/// The name a conversation begins under: its own where it has one, else the one its viewers
/// know from the runner before, else one the daemon makes.
fn name_of(config: &RunnerConfig, session: &str) -> String {
    let rebuild = config.rebuild.as_ref();
    let kept = || rebuild.and_then(|rebuild| rebuild.stand_in.clone());
    match &config.start {
        LaunchStart::Resume { .. } => session.to_owned(),
        LaunchStart::New { .. } => {
            let named = config.named.clone().or_else(kept);
            named.unwrap_or_else(|| session.to_owned())
        }
        LaunchStart::Fork { .. } => kept().unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
    }
}

/// A new conversation is named by `agy` alone: the id its start has is a stand-in. One it named
/// and nobody heard a word of is begun anew where it kept nothing of it.
fn agy_start(config: &RunnerConfig, session: String) -> AgyStart {
    match &config.start {
        LaunchStart::New { .. } => match &config.named {
            Some(named) => AgyStart::Unheard {
                session: named.clone(),
            },
            None => AgyStart::New,
        },
        LaunchStart::Resume { .. } => AgyStart::Resume { session },
        LaunchStart::Fork { .. } => AgyStart::Fork {
            session,
            before: None,
        },
    }
}
