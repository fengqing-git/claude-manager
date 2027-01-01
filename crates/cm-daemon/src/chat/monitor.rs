//! What the service follows of each runner for as long as it runs, viewers or not: which
//! conversation it is now (`/clear`, a fork named), the list entry to tell (none for a fork's
//! stand-in), whether a plugin still has it, when a limit it keeps messages for is over, and
//! what it holds while nobody watches. A conversation that ended and nobody watched for ten
//! minutes is let go, and a turn it may have left running goes on; one nobody watches that holds
//! more than 24 MiB drops its full texts.

use std::sync::{Arc, Weak};

use cm_model::InstanceId;
use cm_proto::chat::{
    ChatControls, ChatEventBody, ChatOpened, ChatRef, ItemBody, OpenChat, Timestamp,
};
use cm_proto::{ChatHostRecovery, ChatRecoveryState};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::{RecvError, TryRecvError};
use tokio::time::Instant;

use super::engines::Remembered;
use super::handle::RunnerStatus;
use super::limit_over::{LimitClock, LimitOver};
use super::list::{Throttle, entry};
use super::phone_hosts::is_tabs;
use super::plugin_chats::runs_for_plugin;
use super::record_lookup::says_gone;
use super::runners::RunnerEvent;
use super::running_tasks::TaskThrottle;
use super::service::{ChatChange, ChatService, Live, MAX_UNWATCHED_BYTES};
use super::sub_sessions::{Went, hear_while_running, went};
use crate::chat_host::Host;
use crate::providers::traits;

pub(super) fn spawn(service: &Arc<ChatService>, live: &Arc<Live>) {
    tokio::spawn(run(Arc::downgrade(service), Arc::clone(live)));
}

async fn subscribe(
    service: &Weak<ChatService>,
    live: &Live,
    era: u64,
) -> Option<broadcast::Receiver<RunnerEvent>> {
    let chat = live.chat();
    let request = OpenChat {
        chat,
        epoch: None,
        after: None,
    };
    let opened = live.runner.open(request).await.ok()?;
    if let ChatOpened::Snapshot(snapshot) = &opened.opened {
        learn(service, live, era, &snapshot.chat, &snapshot.controls);
    }
    Some(opened.events)
}

/// What a conversation's controls tell of its account's new conversations. `era`: the default
/// the account's Claude Code had when it started (`KnownControls::era`). One with Codex tells
/// nothing: its models are none of Claude Code's.
fn learn(
    service: &Weak<ChatService>,
    live: &Live,
    era: u64,
    chat: &ChatRef,
    controls: &ChatControls,
) {
    if traits(live.host.provider).is_read_by_account {
        return;
    }
    let Some(service) = service.upgrade() else {
        return;
    };
    let is_own_pick = {
        let status = live.runner.status();
        let status = status.borrow();
        status.running.model.is_none() && !status.is_resumed
    };
    service.known.saw(chat.instance, era, controls, is_own_pick);
}

/// What the conversation told: which one it is now, what its account's new ones start with, its
/// cards (`teller`: none for a team's), and what its sub-sessions' rules make of it.
fn heard(
    service: &Weak<ChatService>,
    teller: &Weak<ChatService>,
    live: &Arc<Live>,
    era: u64,
    event: RunnerEvent,
) {
    let Some(strong) = service.upgrade() else {
        return;
    };
    match event {
        RunnerEvent::Succeeded { previous, next } => {
            strong.succeeded(&live.host.id, previous, next);
        }
        RunnerEvent::Events { chat, events } => {
            for event in events.iter() {
                if let ChatEventBody::ControlsChanged { controls } = &event.body {
                    learn(service, live, era, &chat, controls);
                }
            }
            strong.sub_sessions.saw(live, &events);
            if events.iter().any(|event| is_of_card(&event.body))
                && let Some(teller) = teller.upgrade()
            {
                teller.tell_cards(&chat);
            }
        }
        RunnerEvent::AppRequest(request) => {
            strong.sub_sessions.request(live, request);
        }
        RunnerEvent::Named { chat, .. } => strong.renamed(&live.host.id, &chat),
        RunnerEvent::DesktopChanged => {}
    }
}

/// Hears what the conversation tells, for as long as its monitor runs.
struct Listener {
    service: Weak<ChatService>,
    /// Who hears of its cards: nobody of a team's.
    teller: Weak<ChatService>,
    live: Arc<Live>,
    era: u64,
    events: Option<broadcast::Receiver<RunnerEvent>>,
}

impl Listener {
    /// All it tells from now on.
    async fn follow(&mut self) {
        self.events = subscribe(&self.service, &self.live, self.era).await;
        watch_sub_sessions(&self.service, &self.live).await;
    }

    async fn next(&mut self) -> Result<RunnerEvent, RecvError> {
        match &mut self.events {
            Some(events) => events.recv().await,
            None => std::future::pending().await,
        }
    }

    fn hear(&self, event: RunnerEvent) {
        heard(&self.service, &self.teller, &self.live, self.era, event);
    }

    async fn take(&mut self, next: Result<RunnerEvent, RecvError>) {
        match next {
            Ok(event) => self.hear(event),
            Err(RecvError::Lagged(skipped)) => {
                tracing::warn!(host = %self.live.host.id, skipped, "the chat service fell behind a conversation");
                self.follow().await;
            }
            // Its runner ended: the one rebuilt after it, if any, is followed from here.
            Err(RecvError::Closed) => self.follow().await,
        }
    }

    /// Waits for `work` with the links, which may take a while, and listens meanwhile: what
    /// `/clear` ended is to be found as that at once.
    async fn during<T>(&mut self, work: impl Future<Output = T>) -> T {
        tokio::pin!(work);
        loop {
            let next = tokio::select! {
                done = &mut work => return done,
                next = self.next() => next,
            };
            self.take(next).await;
        }
    }
}

/// A conversation its plugin lost, to the person or to its end, is kept for it no longer.
fn leave_plugin(live: &Live, now: &RunnerStatus) {
    if !runs_for_plugin(now) {
        live.host.set_runs_for_plugin(false);
    }
}

/// What is kept of the conversation goes with it from the id it went by so far to `now`: any but
/// Claude names it only once it is open, and Codex again where it forgot one. `/clear` leaves an
/// earlier conversation, which keeps its title and its pin; whose sub-session it is, and which are
/// its own, goes along then too (`sub_sessions::went`). To a copy for another account all of it
/// goes at once, elsewhere (`account_copy`).
async fn carry(service: &Weak<ChatService>, live: &Live, goes_by: &mut ChatRef, now: &ChatRef) {
    if goes_by == now {
        return;
    }
    let former = std::mem::replace(goes_by, now.clone());
    let is_same = traits(live.host.provider).names_conversations || live.is_stand_in(&former);
    let Some(service) = service.upgrade() else {
        return;
    };
    let how = if is_same { Went::Named } else { Went::On };
    went(&service, live, (&former, now), how).await;
    let archive = Arc::clone(&service.surroundings.archive);
    drop(service);
    if is_same {
        let account = live.host.instance;
        archive
            .carry_label(account, &former.session, &now.session)
            .await;
    }
}

/// The next change of an account's links: whether it may be one of `account`'s own. Never
/// without an account behind the conversation.
async fn links_changed(
    links: &mut Option<broadcast::Receiver<InstanceId>>,
    account: InstanceId,
) -> bool {
    if let Some(changes) = links {
        match changes.recv().await {
            Ok(changed) => return changed == account,
            Err(RecvError::Lagged(_)) => return true,
            Err(RecvError::Closed) => *links = None,
        }
    }
    std::future::pending().await
}

async fn sleep_or_never(at: Option<Instant>) {
    match at {
        Some(at) => tokio::time::sleep_until(at).await,
        None => std::future::pending().await,
    }
}

/// The conversation is no longer live once its monitor ends, however it ends.
struct Gone {
    service: Weak<ChatService>,
    host: String,
    /// A team's conversation is told to nobody.
    is_told: bool,
}

impl Drop for Gone {
    fn drop(&mut self) {
        if let Some(service) = self.service.upgrade() {
            for chat in service.finished(&self.host) {
                if self.is_told {
                    service.tell(ChatChange::Gone(chat));
                }
            }
        }
    }
}

async fn run(service: Weak<ChatService>, live: Arc<Live>) {
    let host = live.host.id.clone();
    // No account's list shows a team's conversation, whatever session `/clear` gives it before
    // the team names it.
    let is_teams = live.is_teams();
    let gone = Gone {
        service: Weak::clone(&service),
        host: host.clone(),
        is_told: !is_teams,
    };
    let teller = if is_teams {
        Weak::new()
    } else {
        Weak::clone(&service)
    };
    let era = service
        .upgrade()
        .map_or(0, |service| service.known.era(live.chat().instance));
    let mut status = live.runner.status();
    // Before the links are first asked.
    let mut links = service.upgrade().and_then(|service| {
        let store = service.surroundings.archive.links()?;
        Some(store.links().subscribe())
    });
    let mut listener = Listener {
        service: Weak::clone(&service),
        teller: Weak::clone(&teller),
        live: Arc::clone(&live),
        era,
        events: None,
    };
    listener.follow().await;
    let finished = live.runner.finished();
    tokio::pin!(finished);
    let mut throttle = Throttle::default();
    let mut tasks = TaskThrottle::default();
    let mut limit = LimitClock::default();
    let mut engine = Remembered::default();
    let mut tick = tokio::time::interval(
        service
            .upgrade()
            .map_or(super::service::TICK, |service| service.tick()),
    );
    let first = status.borrow_and_update().clone();
    // Its start may be refused before anybody looks.
    let mut ended_at = over_since(&live, &first, is_teams);
    // It may have got its id, or come up, before anybody listened.
    if let Some(service) = service.upgrade() {
        service.renamed(&host, &first.chat);
    }
    let mut goes_by = live.stand_in.clone().unwrap_or_else(|| first.chat.clone());
    carry(&service, &live, &mut goes_by, &first.chat).await;
    if let Some(service) = service.upgrade() {
        service.sub_sessions.changed(&live, &first);
    }
    leave_plugin(&live, &first);
    let remember = |engine: &mut Remembered, now: &RunnerStatus| {
        if !traits(live.host.provider).has_two_sign_ins || live.is_stand_in(&now.chat) {
            return;
        }
        let Some(service) = service.upgrade() else {
            return;
        };
        let (engines, running) = (&*service.surroundings.engines, &now.running);
        let (instance, session) = (live.host.instance, &now.chat.session);
        // A team's says its card's at every start.
        if !is_teams {
            engine.offer(engines, instance, session, running.engine);
        }
        engine.ran(engines, instance, session, running.last_engine);
    };
    remember(&mut engine, &first);
    if !live.is_stand_in(&first.chat) {
        tell(&teller, &live, &first, &mut throttle);
        tell_tasks(
            &teller,
            tasks.offer(&first.chat, &first.tasks, Instant::now()),
        );
    }
    let mut is_let_go = false;
    loop {
        let due = throttle.due();
        let tasks_due = tasks.due();
        let limit_due = {
            // The account's own sign-in has readings that tell.
            let now = status.borrow();
            let kept = now.kept.as_ref().filter(|_| live.host.is_second_sign_in());
            limit.follow(kept, Timestamp::now())
        };
        tokio::select! {
            () = &mut finished => break,
            changed = status.changed() => {
                if changed.is_err() {
                    break;
                }
                let now = status.borrow_and_update().clone();
                leave_plugin(&live, &now);
                let Some(strong) = service.upgrade() else { return };
                strong.renamed(&host, &now.chat);
                drop(strong);
                listener.during(carry(&service, &live, &mut goes_by, &now.chat)).await;
                let Some(strong) = service.upgrade() else { return };
                strong.sub_sessions.changed(&live, &now);
                remember(&mut engine, &now);
                if ended_at.is_none() {
                    ended_at = over_since(&live, &now, is_teams);
                }
                drop(strong);
                if !live.is_stand_in(&now.chat) {
                    tell(&teller, &live, &now, &mut throttle);
                    tell_tasks(&teller, tasks.offer(&now.chat, &now.tasks, Instant::now()));
                }
            }
            is_own = links_changed(&mut links, live.host.instance) => {
                let now = status.borrow().clone();
                let Some(strong) = service.upgrade() else { return };
                listener.during(hear_while_running(&strong, &live, &now)).await;
                if !is_own {
                    // What came of it for this account is told as a change of its own.
                    continue;
                }
                strong.sub_sessions.moved(&strong, &live, &now);
                drop(strong);
                if !live.is_stand_in(&now.chat) {
                    tell(&teller, &live, &now, &mut throttle);
                }
            }
            next = listener.next() => listener.take(next).await,
            () = sleep_or_never(due) => told(&teller, throttle.take_due(Instant::now())),
            () = sleep_or_never(tasks_due) => {
                tell_tasks(&teller, tasks.take_due(Instant::now()));
            }
            () = sleep_or_never(limit_due) => {
                let now = status.borrow().clone();
                if limit.take_over(Timestamp::now())
                    && let Some(service) = teller.upgrade()
                    && let Some(over) = LimitOver::of(&service, &live, &now)
                {
                    service.tell_limit_over(over);
                }
            }
            _ = tick.tick() => {
                let Some(service) = service.upgrade() else { return };
                // The one it is under may have come where this account can see it.
                let now = status.borrow().clone();
                listener.during(hear_while_running(&service, &live, &now)).await;
                if look_over(&service, &live, ended_at).await {
                    live.runner.give_way().await;
                    is_let_go = true;
                    break;
                }
            }
        }
    }
    // What it told as it ended may still be unread, its end above all; what it asked goes with it.
    while let Some(events) = &mut listener.events {
        match events.try_recv() {
            Ok(RunnerEvent::AppRequest(_)) | Err(TryRecvError::Lagged(_)) => {}
            Ok(event) => listener.hear(event),
            Err(TryRecvError::Empty | TryRecvError::Closed) => break,
        }
    }
    // It may have been named as it ended.
    let last = status.borrow().chat.clone();
    carry(&service, &live, &mut goes_by, &last).await;
    // Nothing ends it with its plugin from here on.
    live.host.set_runs_for_plugin(false);
    tell_tasks(&teller, tasks.finish());
    if let Some(service) = service.upgrade() {
        service.sub_sessions.forget(&host);
    }
    drop(gone);
    // Only what the service let go itself: a runner that ended with the daemon leaves its host
    // for the next one's [繼續].
    if is_let_go && let Some(service) = service.upgrade() {
        service.let_go(&live.host).await;
    }
}

/// Since when a conversation is over, as it is first seen to be: that Claude Code has no record
/// of it is told then.
fn over_since(live: &Live, now: &RunnerStatus, is_teams: bool) -> Option<Instant> {
    now.ended?;
    if !is_teams && live.host.provider.is_claude() {
        note_gone_record(live, now);
    }
    Some(Instant::now())
}

/// A conversation that ended because Claude Code has no record of it: its host tells the window,
/// which offers what is left to do. A team's is its crew's to go on with.
fn note_gone_record(live: &Live, now: &RunnerStatus) {
    let session = &now.chat.session;
    if now
        .last_words
        .as_deref()
        .is_some_and(|words| says_gone(words, session))
    {
        tracing::info!(host = %live.host.id, "Claude Code has no record of the conversation");
        live.host.record_is_gone(session);
    }
}

/// The sub-session rules follow the conversation from here, its requests not answered yet too.
async fn watch_sub_sessions(service: &Weak<ChatService>, live: &Arc<Live>) {
    if let Some(service) = service.upgrade() {
        service.sub_sessions.watch(live).await;
    }
}

fn is_of_card(event: &ChatEventBody) -> bool {
    match event {
        ChatEventBody::ItemAdded { item } | ChatEventBody::ItemChanged { item } => {
            matches!(item.body, ItemBody::Card(_))
        }
        _ => false,
    }
}

/// The conversation's entry as it is `now`, told when it is due.
fn tell(service: &Weak<ChatService>, live: &Live, now: &RunnerStatus, throttle: &mut Throttle) {
    let Some(strong) = service.upgrade() else {
        return;
    };
    told(
        service,
        throttle.offer(entry(&strong, live, now), Instant::now()),
    );
}

fn told(service: &Weak<ChatService>, entry: Option<cm_proto::chat::ChatListEntry>) {
    if let (Some(service), Some(entry)) = (service.upgrade(), entry) {
        service.tell(ChatChange::Listed(Box::new(entry)));
    }
}

fn tell_tasks(
    service: &Weak<ChatService>,
    changes: impl IntoIterator<Item = cm_proto::ChatRunningTasks>,
) {
    let Some(service) = service.upgrade() else {
        return;
    };
    for change in changes {
        service.tell_tasks(change);
    }
}

/// Whether the runner is to be let go; drops the full texts of a large one nobody watches.
async fn look_over(service: &ChatService, live: &Live, ended_at: Option<Instant>) -> bool {
    let now = Instant::now();
    service.sweep(now);
    let chat = live.chat();
    let unwatched = service
        .watchers
        .unwatched_since(&chat, ended_at.unwrap_or(now));
    if let (Some(_), Some(since)) = (ended_at, unwatched)
        && now.saturating_duration_since(since) >= service.kept()
        && !waits_in_its_tab(&live.host)
    {
        tracing::info!(host = %live.host.id, "let go of a conversation that ended");
        return true;
    }
    if unwatched.is_some()
        && let Ok(bytes) = live.runner.approx_bytes().await
        && bytes > MAX_UNWATCHED_BYTES
    {
        tracing::info!(host = %live.host.id, bytes, "dropped the full texts of a conversation nobody watches");
        let _ = live.runner.drop_full_texts().await;
    }
    false
}

/// One without a terminal that broke too often: what it ran may go on, which only its runner stops
/// should the person close the tab instead of going on with it.
fn waits_in_its_tab(host: &Host) -> bool {
    let state = host.lock();
    let is_stopped = |recovery: &ChatHostRecovery| recovery.state == ChatRecoveryState::Stopped;
    !traits(host.provider).runs_in_terminal
        && state.recovery.as_ref().is_some_and(is_stopped)
        && is_tabs(&state.record)
}

#[cfg(all(test, feature = "fake", unix))]
#[path = "monitor_tests.rs"]
mod tests;
