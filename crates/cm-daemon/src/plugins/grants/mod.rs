//! Granted sessions (`docs/plugins.md`〈授權會話〉): someone else uses Claude Manager on this
//! computer through an official plugin, as if they sat at it, but for what `policy` leaves to
//! the person here. There is one at a time; the person allows each, sees it while it lasts and
//! may end it whenever they like. Without a window of the app to do so in, it ends by itself.
//!
//! The daemon takes a session's connections at an endpoint of its own (`endpoint`), which the
//! plugin hands the other side's on to, and serves them as it serves the app's but for where
//! they came in (`crate::origin`). It listens on no network itself.

mod audit;
mod clock;
mod endpoint;
pub(crate) mod handlers;
mod keeper;
pub(crate) mod policy;
mod ports;
mod session;
mod state;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::Duration;

use cm_platform::ProcessIdentity;
use cm_platform::ipc::{Cutter, Stream};
use cm_plugin_channel::ApiError;
use cm_plugin_channel::official::{
    RequestSession, SESSIONS_CHANGED, SessionChanged, SessionRequested, SessionState,
};
use cm_proto::{
    ApiError as DaemonError, PluginGrantEnd, PluginGrantRecord, PluginGrantState, PluginGrants,
    PluginGrantsChanged,
};
use jiff::Timestamp;
use serde_json::Value;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use uuid::Uuid;

pub(crate) use self::audit::close_records;
use self::endpoint::{Door, Endpoint};
use self::ports::{DaemonPorts, Ports};
pub(crate) use self::session::{Passage, Session};
pub(crate) use self::state::Plugin;
use self::state::{Now, Open, Peer, State};
use super::news::{Keep, News};
use crate::daemon::Daemon;

/// The most connections of one session at a time.
const MAX_CONNECTIONS: usize = 64;
/// The longest a stopping daemon waits for the last record.
const CLOSING: Duration = Duration::from_secs(5);
/// The longest an answer waits for whoever was served to be done, once their connections are cut.
const LEAVING: Duration = Duration::from_secs(5);

/// The run of a plugin that asks.
pub(super) struct Asker {
    pub(super) plugin: Plugin,
    /// Its program, when the system knows it.
    pub(super) program: Option<ProcessIdentity>,
    /// Cancelled as soon as the run is to stop.
    pub(super) stop: CancellationToken,
    /// Cancelled once it has ended, for whatever reason.
    pub(super) ended: CancellationToken,
}

pub(crate) struct Grants {
    news: Arc<News>,
    ports: OnceLock<Arc<dyn Ports>>,
    state: Mutex<State>,
    /// Numbers the connections.
    next: AtomicU64,
    /// One for each session, until its record is complete.
    keepers: TaskTracker,
    /// Moves whenever a session opens or ends.
    changes: watch::Sender<u64>,
}

fn stopping() -> ApiError {
    ApiError::unavailable("no session can start while this is stopping")
}

impl Grants {
    pub(super) fn new(news: Arc<News>) -> Self {
        Self {
            news,
            ports: OnceLock::new(),
            state: Mutex::default(),
            next: AtomicU64::new(1),
            keepers: TaskTracker::new(),
            changes: watch::Sender::new(0),
        }
    }

    /// Gives sessions their way to the daemon, once it is whole.
    pub(super) fn attach(&self, daemon: &Arc<Daemon>) {
        let _ = self.ports.set(Arc::new(DaemonPorts::new(daemon)));
    }

    /// Whether the plugin `plugin` has a session open: asked for, allowed or in use.
    pub(crate) fn hosts(&self, plugin: &str) -> bool {
        self.at(Now::read())
            .open
            .as_ref()
            .is_some_and(|open| open.plugin.id == plugin)
    }

    /// Moves whenever a session opens or ends.
    pub(crate) fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn moved(&self) {
        self.changes
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Every change leaves it whole, even one interrupted by a panic.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The state at `now`: a session whose time is up is over, even before its keeper looked.
    fn at(&self, now: Now) -> MutexGuard<'_, State> {
        let mut state = self.lock();
        if let Some(why) = state.open.as_ref().and_then(|open| open.overdue(now)) {
            self.finish(&mut state, why);
        }
        state
    }

    /// A plugin asks for a session: the app asks the person. The rest it hears as events.
    pub(super) fn request(
        self: &Arc<Self>,
        asker: Asker,
        asked: RequestSession,
    ) -> Result<SessionRequested, ApiError> {
        let peer = Peer::new(&asked)?;
        let ports = self.ports.get().ok_or_else(stopping)?;
        let program = asker.program.ok_or_else(|| {
            ApiError::unavailable("the system does not say which program the plugin is")
        })?;
        let now = Now::read();
        let mut state = self.at(now);
        if state.is_closed || asker.stop.is_cancelled() {
            return Err(stopping());
        }
        if state.open.is_some() {
            let busy = ApiError::unavailable("there is a session on this computer already");
            return Err(busy.with_app_code("busy"));
        }
        if !ports.is_signed_in() {
            let nobody = ApiError::unavailable("nobody is signed in to Claude Manager");
            return Err(nobody.with_app_code("auth_required"));
        }
        state
            .count_question(now.steady)
            .map_err(ApiError::rate_limited)?;
        let (open, records) = Open::asked(asker.plugin, program, peer, ports.language(), now);
        tracing::info!(grant = %open.id, plugin = %open.plugin.slug, "a plugin asked for a session");
        let id = open.id;
        let requested = SessionRequested {
            grant: id.to_string(),
            until: open.until().to_string(),
            protocol: cm_proto::PROTOCOL_VERSION,
        };
        state.open = Some(open);
        self.moved();
        self.announce(&state);
        ports.show_app();
        let keep = keeper::keep(
            Arc::clone(self),
            Arc::clone(ports),
            id,
            asker.ended,
            records,
        );
        self.keepers.spawn(keep);
        Ok(requested)
    }

    /// The person decided. Refusing always counts, also once it was allowed.
    pub(super) fn answer(self: &Arc<Self>, grant: &str, allow: bool) -> Result<(), DaemonError> {
        let now = Now::read();
        let mut state = self.at(now);
        let found = state.open.as_mut().filter(|open| open.is(grant));
        let (Some(open), Some(ports)) = (found, self.ports.get()) else {
            return Err(DaemonError::not_found("grant", grant));
        };
        let is_asking = open.state == PluginGrantState::Asking;
        if !allow {
            let why = if is_asking {
                PluginGrantEnd::Refused
            } else {
                PluginGrantEnd::ByPerson
            };
            self.finish(&mut state, why);
        } else if is_asking {
            let door = Door {
                grants: Arc::clone(self),
                ports: Arc::clone(ports),
                id: open.id,
                program: open.program.clone(),
            };
            match Endpoint::open(ports.endpoint(open.id), door) {
                Ok(endpoint) => {
                    open.allow(endpoint, now);
                    tracing::info!(%grant, "the person allowed a session");
                    self.announce(&state);
                }
                Err(error) => {
                    tracing::warn!(%error, %grant, "a session's endpoint could not be opened");
                    self.finish(&mut state, PluginGrantEnd::Failed);
                }
            }
        }
        Ok(())
    }

    /// The plugin `plugin` ends its session or takes its request back.
    pub(super) async fn end_for(&self, plugin: &str, grant: &str) -> Result<(), ApiError> {
        let leaving = {
            let mut state = self.at(Now::read());
            if let Some(open) = state.open.as_ref().filter(|open| open.is(grant)) {
                if open.plugin.id != plugin {
                    return Err(ApiError::not_found("this plugin has no such session"));
                }
                self.finish(&mut state, PluginGrantEnd::ByPlugin);
            }
            state.leaving.clone()
        };
        gone(leaving).await;
        Ok(())
    }

    /// The person ends it.
    async fn end(&self, grant: &str) {
        let leaving = {
            let mut state = self.at(Now::read());
            if state.open.as_ref().is_some_and(|open| open.is(grant)) {
                self.finish(&mut state, PluginGrantEnd::ByPerson);
            }
            state.leaving.clone()
        };
        gone(leaving).await;
    }

    /// Ends the session of the plugin `plugin`, which is about to stop for `why`.
    pub(super) fn plugin_stops(&self, plugin: &str, why: PluginGrantEnd) {
        let mut state = self.lock();
        if state
            .open
            .as_ref()
            .is_some_and(|open| open.plugin.id == plugin)
        {
            self.finish(&mut state, why);
        }
    }

    /// Nobody is signed in any more, or someone else is.
    pub(super) fn sign_out(&self) {
        self.finish(&mut self.lock(), PluginGrantEnd::SignedOut);
    }

    /// The daemon stops: no session starts any more, and the last record is written while the
    /// database still takes it.
    pub(super) async fn close(&self) {
        {
            let mut state = self.lock();
            state.is_closed = true;
            self.finish(&mut state, PluginGrantEnd::DaemonStopped);
        }
        self.keepers.close();
        if tokio::time::timeout(CLOSING, self.keepers.wait())
            .await
            .is_err()
        {
            tracing::warn!("a granted session's last record may be missing");
        }
    }

    /// Ends what is open, if anything is, and tells everyone.
    fn finish(&self, state: &mut State, why: PluginGrantEnd) {
        let Some(open) = state.open.take() else {
            return;
        };
        self.moved();
        let plugin = open.plugin.id.clone();
        let grant = open.id.to_string();
        state.leaving = open.tasks();
        let row = open.end(why, Timestamp::now());
        let reason = audit::word(why);
        tracing::info!(%grant, reason, connections = row.connections, "a session is over");
        self.show(state, Some(audit::record(row)));
        let ended = SessionChanged {
            grant,
            state: SessionState::Ended,
            until: None,
            endpoint: None,
            reason: Some(reason),
        };
        self.news
            .tell(&plugin, SESSIONS_CHANGED, Keep::NEWEST, &ended);
    }

    /// Tells the app's windows what there is now.
    fn show(&self, state: &State, ended: Option<PluginGrantRecord>) {
        if let Some(ports) = self.ports.get() {
            let PluginGrants { grants } = state.views(ports.language());
            ports.publish(PluginGrantsChanged { grants, ended });
        }
    }

    /// The session came to a new state: the app's windows and its plugin hear of it.
    fn announce(&self, state: &State) {
        self.show(state, None);
        if let Some(open) = &state.open {
            self.news.tell(
                &open.plugin.id,
                SESSIONS_CHANGED,
                Keep::NEWEST,
                &open.told(),
            );
        }
    }

    /// Takes a connection of the plugin's program into the session `id`, unless that is over or
    /// has as many as it may.
    fn connect(self: &Arc<Self>, id: Uuid, stream: &Stream) -> Option<Session> {
        let mut state = self.at(Now::read());
        let open = state.open_with(id)?;
        if open.connections() >= MAX_CONNECTIONS {
            tracing::warn!(grant = %id, "a granted session has too many connections");
            return None;
        }
        let cutter = Cutter::of(stream)
            .inspect_err(
                |error| tracing::warn!(%error, grant = %id, "a connection could not be taken"),
            )
            .ok()?;
        let number = self.next.fetch_add(1, Ordering::Relaxed);
        open.add(number, cutter);
        Some(Session {
            grants: Arc::clone(self),
            id,
            number,
        })
    }

    /// The daemon welcomed the connection `number` of the session `id`.
    fn greeted(&self, id: Uuid, number: u64) {
        let now = Now::read();
        let mut state = self.at(now);
        let Some(open) = state.open_with(id) else {
            return;
        };
        let greeted = open.greet(number, now);
        if greeted.is_first {
            tracing::info!(grant = %id, "a granted session is in use");
            self.announce(&state);
        } else if greeted.is_only {
            self.show(&state, None);
        }
    }

    /// Whether the session `id` still goes on.
    fn goes_on(&self, id: Uuid) -> bool {
        self.at(Now::read()).open_with(id).is_some()
    }

    /// Whether the session `id` still goes on and may call `method` with `params`.
    fn passage(&self, id: Uuid, method: &str, params: &Value) -> Passage {
        let refusal = policy::refusal(method, params);
        let mut state = self.at(Now::read());
        let Some(open) = state.open_with(id) else {
            return Passage::Over;
        };
        match refusal {
            Some(refusal) => {
                open.count(&refusal);
                Passage::Refused(refusal.error())
            }
            None => Passage::Open,
        }
    }

    /// The connection `number` of the session `id` is over.
    fn disconnected(&self, id: Uuid, number: u64) {
        let mut state = self.lock();
        let was_last = state.open_with(id).is_some_and(|open| open.remove(number));
        if was_last {
            self.show(&state, None);
        }
    }
}

/// Waits until whoever was served is done, within reason: their connections are cut already.
async fn gone(leaving: Option<TaskTracker>) {
    if let Some(tasks) = leaving
        && tokio::time::timeout(LEAVING, tasks.wait()).await.is_err()
    {
        tracing::debug!("a granted session's last requests are still running");
    }
}

#[cfg(test)]
pub(super) mod testing;
#[cfg(test)]
mod tests;
