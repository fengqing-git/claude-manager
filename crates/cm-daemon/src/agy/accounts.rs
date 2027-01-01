//! Each account's agy while the account has one: what is known of it (`known`), and what goes on
//! for it while the account can run (`line`). The account's status shows it to clients.

use std::collections::HashMap;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, Weak};

use async_trait::async_trait;
use cm_instance::AgyInstall;
use cm_model::{Instance, InstanceId};
use cm_proto::{
    ApiError, BrowserStatus, ErrorCode, Event, InstanceState, ProviderModels, ProviderProblem,
    ProviderQuota, ProviderSignIn, ProviderSignInWay, ProviderStatus, provider,
};
use jiff::Timestamp;
use tokio::sync::broadcast::error::RecvError;
use tokio::sync::{broadcast, watch};
use tokio_util::task::AbortOnDropHandle;

use super::known::Known;
use super::line::Line;
use super::seen::{self, KeptModels, Seen};
use super::sign_in::ensure_running;
use super::{AGY, change, ready};
use crate::daemon::Daemon;
use crate::providers::accounts::{ProviderAccounts, ProviderNews, Removed};
use crate::providers::end_conversations;
use crate::resolve;
use crate::runtime::AgyLoginWay;
use crate::store_handle::StoreHandle;

/// Whoever falls further behind looks at every account again.
const CHANGES_KEPT: usize = 256;
/// Each conversation is a program of its own with some 180 MB.
const MAX_CHATS: u32 = 12;

pub(crate) struct Accounts {
    daemon: OnceLock<Weak<Daemon>>,
    /// Those that have agy.
    entries: Mutex<HashMap<InstanceId, Entry>>,
    changes: broadcast::Sender<InstanceId>,
}

struct Entry {
    known: Known,
    /// What of it the database has.
    saved: Arc<tokio::sync::Mutex<Seen>>,
    following: Option<Following>,
}

/// What goes on for an account that can run.
struct Following {
    install: watch::Receiver<AgyInstall>,
    line: Arc<Line>,
    _task: AbortOnDropHandle<()>,
}

impl Drop for Following {
    fn drop(&mut self) {
        self.line.drop_sign_in();
    }
}

impl Entry {
    fn new(seen: Seen, chat_limit: Option<u32>) -> Self {
        Self {
            saved: Arc::new(tokio::sync::Mutex::new(seen.clone())),
            known: Known::as_seen(seen, chat_limit),
            following: None,
        }
    }

    /// Of an account that got it just now, or that came in a copy with it: the status says so
    /// first, and the database has that by then.
    fn as_shown(shown: &ProviderStatus) -> Self {
        let sign_in = shown.sign_in.clone();
        let seen = Seen {
            sign_in,
            ..Seen::default()
        };
        Self::new(seen, None)
    }
}

impl Accounts {
    /// With what an earlier daemon saw of each of `instances` that has agy.
    pub(crate) async fn load(store: &StoreHandle, instances: &[Instance]) -> Arc<Self> {
        let mut seen = seen::load(store).await;
        let entries = instances
            .iter()
            .filter(|instance| instance.has_antigravity)
            .map(|instance| {
                let (seen, chat_limit) = seen.remove(&instance.id).unwrap_or_default();
                (instance.id, Entry::new(seen, chat_limit))
            });
        Arc::new(Self {
            daemon: OnceLock::new(),
            entries: Mutex::new(entries.collect()),
            changes: broadcast::channel(CHANGES_KEPT).0,
        })
    }

    pub(crate) fn bind(&self, daemon: &Arc<Daemon>) {
        let _ = self.daemon.set(Arc::downgrade(daemon));
    }

    fn daemon(&self) -> Result<Arc<Daemon>, ApiError> {
        let daemon = self.daemon.get().and_then(Weak::upgrade);
        daemon.ok_or_else(|| ApiError::internal("the daemon is stopping"))
    }

    fn entries(&self) -> MutexGuard<'_, HashMap<InstanceId, Entry>> {
        // Every change leaves an entry whole.
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn known(&self, id: InstanceId) -> Option<Known> {
        Some(self.entries().get(&id)?.known.clone())
    }

    /// The sign-in of `started_at` gets to show that it begins only now.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) async fn show_sign_in_begun(
        &self,
        id: InstanceId,
        started_at: Timestamp,
        way: cm_proto::ProviderSignInKind,
    ) -> Result<(), ApiError> {
        self.line(id)?.show_begun(started_at, way).await;
        Ok(())
    }

    fn line(&self, id: InstanceId) -> Result<Arc<Line>, ApiError> {
        let followed = || {
            let entries = self.entries();
            let following = entries.get(&id)?.following.as_ref()?;
            Some(Arc::clone(&following.line))
        };
        if let Some(line) = followed() {
            return Ok(line);
        }
        // One that got it just now.
        self.track(&self.daemon()?, id);
        followed().ok_or_else(|| provider::missing(AGY))
    }

    fn shown(&self, id: InstanceId) -> Result<ProviderStatus, ApiError> {
        self.status(id).ok_or_else(|| provider::missing(AGY))
    }

    pub(super) async fn give_up_sign_in(&self, id: InstanceId) {
        if let Ok(line) = self.line(id) {
            line.give_up_sign_in().await;
        }
    }

    pub(super) fn look_soon(&self, id: InstanceId) {
        if let Ok(line) = self.line(id) {
            line.look_soon();
        }
    }

    /// Follows the account's agy from now on, or no more, as the account has it now.
    fn track(&self, daemon: &Arc<Daemon>, id: InstanceId) {
        let Some(handle) = daemon.instances.get(id) else {
            return;
        };
        let (shown, is_deleting) = handle.with_status(|status| {
            let mut all = status.providers.iter();
            let shown = all.find(|shown| shown.provider == AGY).cloned();
            (shown, status.state == InstanceState::Deleting)
        });
        if is_deleting {
            return;
        }
        let Some(shown) = shown else {
            self.forget(id);
            return;
        };
        let mut entries = self.entries();
        let entry = entries.entry(id).or_insert_with(|| Entry::as_shown(&shown));
        if let Some(account) = handle.account() {
            let install = account.agy_install();
            let is_followed = entry
                .following
                .as_ref()
                .is_some_and(|following| following.install.same_channel(&install));
            if !is_followed {
                let line = Arc::new(Line::new(
                    id,
                    handle.clone(),
                    account.clone(),
                    daemon,
                    Arc::clone(&entry.saved),
                ));
                // Nothing that went on in another one goes on in this.
                entry.known.signing_in = None;
                // It gets no further than here before the entry has it.
                let task = tokio::spawn(follow_install(Arc::clone(&line), install.clone()));
                entry.following = Some(Following {
                    install,
                    line,
                    _task: AbortOnDropHandle::new(task),
                });
            }
        }
        let now = entry.known.status();
        if shown != now {
            handle.set_provider(now);
        }
    }

    fn track_all(&self, daemon: &Arc<Daemon>) {
        let gone: Vec<_> = {
            let entries = self.entries();
            let ids = entries.keys().copied();
            ids.filter(|id| daemon.instances.get(*id).is_none())
                .collect()
        };
        for id in gone {
            self.forget(id);
        }
        for (id, _) in daemon.instances.all_with_ids() {
            self.track(daemon, id);
        }
    }

    /// The account has no agy any more, or is gone itself.
    pub(super) fn forget(&self, id: InstanceId) {
        let forgotten = self.entries().remove(&id);
        if forgotten.is_some() {
            let _ = self.changes.send(id);
        }
    }

    /// Changes what is known of the account's agy, and tells of what that changes. `None` where
    /// the account has none any more, or another line.
    pub(super) fn change<T>(&self, line: &Line, change: impl FnOnce(&mut Known) -> T) -> Option<T> {
        let mut entries = self.entries();
        let entry = entries.get_mut(&line.id)?;
        let following = entry.following.as_ref()?;
        if !std::ptr::eq(Arc::as_ptr(&following.line), line) {
            return None;
        }
        let before = entry.known.clone();
        let changed = change(&mut entry.known);
        if entry.known != before {
            let now = entry.known.status();
            if now != before.status() {
                line.handle.set_provider(now);
            }
            let _ = self.changes.send(line.id);
        }
        Some(changed)
    }

    fn take_news(&self, line: &Line, news: ProviderNews) -> Then {
        let then = match news {
            ProviderNews::Problem(problem) => self.change(line, |known| {
                known.take_problem(problem);
                if known.is_suspended() {
                    Then::End
                } else {
                    Then::Nothing
                }
            }),
            ProviderNews::SignedOut => self.change(line, |known| {
                known.sign_in_ended();
                if matches!(known.seen.sign_in, ProviderSignIn::Ended { .. }) {
                    Then::Nothing
                } else {
                    Then::Look
                }
            }),
            ProviderNews::Worked => self.change(line, |known| {
                known.worked();
                if ready::is_anybody(&known.seen.sign_in) {
                    Then::Nothing
                } else {
                    Then::Look
                }
            }),
            ProviderNews::Models {
                models,
                default_model,
            } => {
                let now = KeptModels {
                    models,
                    default_model,
                    read_at: Some(Timestamp::now()),
                };
                self.change(line, |known| {
                    known.take_models(now);
                    Then::Nothing
                })
            }
        };
        // The account has none any more.
        then.unwrap_or(Then::Nothing)
    }

    fn take(&self, daemon: &Arc<Daemon>, event: Result<Event, RecvError>) -> ControlFlow<()> {
        match event {
            Ok(Event::InstanceStatus(changed)) => self.track(daemon, changed.instance),
            Ok(Event::InstanceChanged(view)) => self.track(daemon, view.instance.id),
            // It is still among the accounts for a moment.
            Ok(Event::InstanceRemoved(removed)) => self.forget(removed.id),
            Ok(_) => {}
            Err(RecvError::Lagged(_)) => self.track_all(daemon),
            Err(RecvError::Closed) => return ControlFlow::Break(()),
        }
        ControlFlow::Continue(())
    }
}

#[async_trait]
impl ProviderAccounts for Accounts {
    fn status(&self, account: InstanceId) -> Option<ProviderStatus> {
        if let Some(known) = self.known(account) {
            return Some(known.status());
        }
        // One that got it just now.
        let handle = self.daemon().ok()?.instances.get(account)?;
        handle.with_status(|status| {
            let mut all = status.providers.iter();
            all.find(|shown| shown.provider == AGY).cloned()
        })
    }

    fn models(&self, account: InstanceId) -> ProviderModels {
        let models = self.known(account).and_then(|known| known.seen.models);
        let KeptModels {
            models,
            default_model,
            read_at,
        } = models.as_deref().cloned().unwrap_or_default();
        ProviderModels {
            instance: account,
            provider: AGY,
            models,
            default_model,
            read_at,
        }
    }

    fn quota(&self, account: InstanceId) -> Option<ProviderQuota> {
        let seen = self.known(account)?.seen;
        // That of a sign-in that ended is still known, and nobody can use it.
        let ProviderSignIn::Account { plan, .. } = seen.sign_in else {
            return None;
        };
        let mut quota = seen.quota?;
        quota.plan = quota.plan.or(plan);
        Some(quota)
    }

    fn is_up(&self, account: InstanceId) -> bool {
        self.line(account).is_ok_and(|line| line.is_running())
    }

    fn sign_ins(&self, account: InstanceId) -> u64 {
        self.known(account).map_or(0, |known| known.sign_ins)
    }

    fn changes(&self) -> broadcast::Receiver<InstanceId> {
        self.changes.subscribe()
    }

    async fn ready(&self, account: InstanceId) -> Result<(), ApiError> {
        let (instance, handle, auth) = {
            let daemon = self.daemon()?;
            let (instance, handle) = resolve::handle(&daemon, &account.to_string()).await?;
            self.track(&daemon, account);
            // The wait is long, and must not keep a daemon that stops.
            (instance, handle, Arc::clone(&daemon.auth))
        };
        let command = instance.command();
        let known = || self.known(account).unwrap_or_default();
        // Nothing starts for what only the person can change. Settings they may have mended.
        if let Some(problem) = &known().seen.problem
            && !matches!(problem, ProviderProblem::SettingsBroken { .. })
        {
            ready::problem(&known(), &command)?;
        }
        ready::install(&instance, &handle, &auth).await?;
        let line = self.line(account)?;
        if ready::is_anybody(&known().seen.sign_in) {
            let settings = line.account.check_agy_settings().await;
            line.learn(|known| known.take_settings(&settings)).await;
            settings?;
        } else {
            // Somebody may have signed in in a terminal.
            line.look_alone(true).await?;
        }
        ready::problem(&known(), &command)?;
        if !ready::is_anybody(&known().seen.sign_in) {
            return Err(ready::signed_out(&command));
        }
        Ok(())
    }

    fn need_quota(&self, account: InstanceId) {
        if let Ok(line) = self.line(account) {
            line.want_quota();
        }
    }

    fn heard(&self, account: InstanceId, news: ProviderNews) {
        if let Ok(line) = self.line(account) {
            // Known at once: what is spawned need not run in the order in which it was heard.
            let then = self.take_news(&line, news);
            tokio::spawn(go_on(line, then));
        }
    }

    async fn sign_in(
        &self,
        account: &Instance,
        way: ProviderSignInWay,
    ) -> Result<ProviderStatus, ApiError> {
        let line = self.line(account.id)?;
        if !line.is_running() {
            // Whoever may not start it learns so at once.
            self.daemon()?.auth.permit(account)?;
        }
        let account = account.clone();
        let id = account.id;
        match way {
            ProviderSignInWay::ApiKey { key, base_url } => {
                line.sign_in_with_key(account, key, base_url).await?;
            }
            ProviderSignInWay::Browser => line.sign_in(account, AgyLoginWay::Browser).await?,
            ProviderSignInWay::Code => line.sign_in(account, AgyLoginWay::Code).await?,
        }
        self.shown(id)
    }

    async fn open_sign_in_page(&self, account: &Instance) -> Result<BrowserStatus, ApiError> {
        self.line(account.id)?.show_sign_in_page()?;
        Ok(BrowserStatus::stopped(account.id))
    }

    async fn submit_code(
        &self,
        account: &Instance,
        code: String,
    ) -> Result<ProviderStatus, ApiError> {
        self.line(account.id)?.submit_code(&code).await?;
        self.shown(account.id)
    }

    async fn cancel_sign_in(&self, account: &Instance) -> Result<(), ApiError> {
        self.line(account.id)?.give_up_sign_in().await;
        Ok(())
    }

    async fn sign_out(&self, account: &Instance) -> Result<ProviderStatus, ApiError> {
        let line = self.line(account.id)?;
        ensure_running(&line, account)?;
        line.sign_out().await?;
        self.shown(account.id)
    }

    /// Never starts Linux. One that could not be installed is tried again.
    async fn refresh(&self, account: &Instance) -> Result<ProviderStatus, ApiError> {
        let line = self.line(account.id)?;
        ensure_running(&line, account)?;
        let has_failed = |known: Known| known.has_failed_to_install();
        if self.known(account.id).is_some_and(has_failed) {
            line.account.want_agy();
        } else {
            line.look().await?;
        }
        self.shown(account.id)
    }

    async fn try_again(&self, account: &Instance) -> Result<ProviderStatus, ApiError> {
        let line = self.line(account.id)?;
        line.learn(|known| known.seen.problem = None).await;
        self.shown(account.id)
    }

    async fn set_chat_limit(
        &self,
        account: &Instance,
        limit: Option<u32>,
    ) -> Result<ProviderStatus, ApiError> {
        if limit.is_some_and(|limit| !(1..=MAX_CHATS).contains(&limit)) {
            let words = format!("the limit is not between 1 and {MAX_CHATS}");
            return Err(ApiError::invalid_request(words).with_param("field", "limit"));
        }
        let (id, line) = (account.id, self.line(account.id)?);
        let store = self.daemon()?.store.clone();
        store
            .call(move |store| store.set_provider_chat_limit(id, AGY, limit))
            .await?;
        line.learn(|known| known.chat_limit = limit).await;
        self.shown(id)
    }

    async fn add(&self, account: InstanceId) -> Result<Instance, ApiError> {
        change::add(&*self.daemon()?, account).await
    }

    async fn remove(&self, account: &Instance, deletes_records: bool) -> Result<Removed, ApiError> {
        change::remove(&*self.daemon()?, account, deletes_records).await
    }
}

/// What is left to do about what a conversation heard.
enum Then {
    Nothing,
    /// Somebody may have changed who is signed in.
    Look,
    /// Nothing goes to Google any more until the person says so.
    End,
}

async fn go_on(line: Arc<Line>, then: Then) {
    line.save().await;
    match then {
        Then::Nothing => {}
        Then::Look => line.look_soon(),
        Then::End => {
            if let Ok(daemon) = line.daemon() {
                end_conversations(&daemon, line.id, AGY).await;
            }
        }
    }
}

/// Hears of each step of the account's installation, and keeps the version it comes to. Once it
/// is there, what there is of a sign-in shows; Google is not asked for that.
async fn follow_install(line: Arc<Line>, mut install: watch::Receiver<AgyInstall>) {
    loop {
        let learned = line.learn(|known| {
            let now = install.borrow_and_update();
            known.take_install(&now, &line.account.command());
        });
        if learned.await.is_none() {
            return;
        }
        if line.is_installed()
            && let Err(error) = line.look_alone(false).await
            && error.code != ErrorCode::InstanceNotRunning
        {
            tracing::debug!(instance = %line.id, code = %error.code, "could not see how an account's agy is signed in");
        }
        if install.changed().await.is_err() {
            return;
        }
    }
}

/// Follows the agy of every account that has it, until the daemon stops.
pub(crate) fn follow(daemon: &Arc<Daemon>) {
    let mut events = daemon.events.subscribe();
    let shutdown = daemon.shutdown.clone();
    daemon.agy.track_all(daemon);
    let daemon = Arc::downgrade(daemon);
    tokio::spawn(async move {
        while let Some(event) = shutdown.run_until_cancelled(events.recv()).await {
            let Some(daemon) = daemon.upgrade() else {
                return;
            };
            if daemon.agy.take(&daemon, event).is_break() {
                return;
            }
        }
    });
}
