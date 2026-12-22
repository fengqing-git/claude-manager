//! The app's single connection to the background service. A supervisor keeps it open,
//! starting the daemon when none answers and reconnecting after it goes away. Requests from
//! the windows, their event feeds, and the menu bar all share it.

mod backoff;
mod daemon_exit;
mod feed;
mod forward;
mod restart;
mod supervisor;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cm_client::{Client, ConnectOptions, Paths, Replace};
use cm_proto::method::{self, Unary};
use cm_proto::{ApiError, ErrorCode, Event, ShutdownParams, Welcome};
use serde::Serialize;
use serde_json::Value;
use tauri::ipc::{Channel, InvokeResponseBody};
use tauri::{AppHandle, Manager, Runtime};
use tokio::sync::watch;

use self::feed::Feed;

/// How long a request made before the first connection waits for it.
const FIRST_CONNECTION_WAIT: Duration = Duration::from_secs(15);
/// The daemon stops accounts before it closes connections: forced after 15 s (25 s while
/// Claude Desktop is open), then up to 5 s for the forced stop, after closing the account
/// browsers.
const DAEMON_STOP_WAIT: Duration = Duration::from_secs(45);

/// How the app is connected to the background service, as the window shows it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub(crate) enum ConnectionState {
    Connecting,
    Connected,
    Reconnecting,
    /// The daemon has not started answering and has been inside a keychain call for a while:
    /// macOS most likely waits for the person to allow it, which it asks again after every
    /// update.
    WaitingForKeychain,
    /// A daemon of another version is still running after an attempt to replace it.
    Incompatible {
        daemon_version: String,
    },
}

/// What native listeners such as the menu bar extra hear from the link.
#[derive(Clone, Copy)]
pub(crate) enum LinkEvent<'a> {
    Connected(&'a Welcome),
    Daemon(&'a Event),
    Disconnected,
}

type Listener = Box<dyn Fn(LinkEvent<'_>) + Send + Sync>;

#[derive(Clone)]
pub(crate) struct DaemonLink {
    shared: Arc<Shared>,
}

struct Shared {
    /// The supervisor's: it replaces a daemon an update left running, even with accounts.
    link_options: ConnectOptions,
    /// For terminals and log tails, which never replace the daemon.
    options: ConnectOptions,
    /// The data folder whose daemon may be waiting on the keychain.
    keychain: Option<Paths>,
    /// The daemon runs on another computer (`CM_REMOTE_DAEMON`), with that computer's accounts:
    /// the app neither stops nor restarts it, and no page may.
    is_remote: bool,
    client: watch::Sender<Option<Arc<Client>>>,
    state: watch::Sender<ConnectionState>,
    feed: Mutex<Feed<Channel<InvokeResponseBody>>>,
    listeners: Mutex<Vec<Listener>>,
    /// Set while the app is stopping the daemon on its way out: no reconnecting then.
    stays_down: AtomicBool,
    /// Whether a supervisor runs; at most one does.
    supervising: AtomicBool,
    /// Whether the person's restart of the daemon is under way; one at a time.
    restarting: AtomicBool,
}

/// The `reason` of a request refused because the daemon runs on another computer, whose own
/// app alone may make it; pages explain it by this.
pub(crate) const REMOTE_REASON: &str = "remote_daemon";

/// Refuses `what` (a method, or what the app was asked to do) while the daemon runs on another
/// computer.
pub(crate) fn remote_refusal(what: &str) -> ApiError {
    ApiError::invalid_request(format!(
        "{what} is left to the app on the computer the background service runs on"
    ))
    .with_param("reason", REMOTE_REASON)
}

/// Refuses `what` when `app`'s daemon runs on another computer.
pub(crate) fn refuse_if_remote<R: Runtime>(app: &AppHandle<R>, what: &str) -> Result<(), ApiError> {
    match app.try_state::<DaemonLink>() {
        Some(link) if link.is_remote() => Err(remote_refusal(what)),
        _ => Ok(()),
    }
}

impl DaemonLink {
    /// While it cannot connect, the link also checks `keychain`'s folder for a daemon waiting
    /// for the person to allow keychain access, and says so
    /// ([`ConnectionState::WaitingForKeychain`]). `is_remote`: the daemon runs on another
    /// computer, which this app never stops it on.
    pub(crate) fn new(
        link_options: ConnectOptions,
        keychain: Option<Paths>,
        is_remote: bool,
    ) -> Self {
        let options = ConnectOptions {
            replace: Replace::Never,
            ..link_options.clone()
        };
        Self {
            shared: Arc::new(Shared {
                link_options,
                options,
                keychain,
                is_remote,
                client: watch::Sender::new(None),
                state: watch::Sender::new(ConnectionState::Connecting),
                feed: Mutex::new(Feed::default()),
                listeners: Mutex::new(Vec::new()),
                stays_down: AtomicBool::new(false),
                supervising: AtomicBool::new(false),
                restarting: AtomicBool::new(false),
            }),
        }
    }

    /// Starts the supervisor. Listeners added before this hear every event.
    pub(crate) fn start(&self) {
        if !self.shared.supervising.swap(true, Ordering::SeqCst) {
            tauri::async_runtime::spawn(supervisor::run(Arc::clone(&self.shared)));
        }
    }

    pub(crate) fn add_listener(&self, listener: impl Fn(LinkEvent<'_>) + Send + Sync + 'static) {
        lock(&self.shared.listeners).push(Box::new(listener));
    }

    /// Options for the separate connections that terminal sessions and log tails use.
    pub(crate) fn options(&self) -> &ConnectOptions {
        &self.shared.options
    }

    /// Whether the daemon runs on another computer (`CM_REMOTE_DAEMON`).
    pub(crate) fn is_remote(&self) -> bool {
        self.shared.is_remote
    }

    pub(crate) fn state(&self) -> ConnectionState {
        self.shared.state.borrow().clone()
    }

    pub(crate) fn watch_state(&self) -> watch::Receiver<ConnectionState> {
        self.shared.state.subscribe()
    }

    /// Forwards one request from the window, unchanged.
    pub(crate) async fn call(&self, method: &str, params: Value) -> Result<Value, ApiError> {
        let client = self.shared.client().await?;
        #[cfg(windows)]
        crate::foreground::lend_to_daemon(client.welcome().pid, method, &params);
        forward::call(&client, method, params, self.shared.is_remote).await
    }

    pub(crate) async fn call_typed<M: Unary>(
        &self,
        params: M::Params,
    ) -> Result<M::Output, ApiError> {
        self.shared.client().await?.call::<M>(params).await
    }

    /// Makes `channel` the event feed of `window`, replacing its earlier one (a reloaded
    /// page).
    pub(crate) fn subscribe(&self, window: &str, channel: Channel<InvokeResponseBody>) {
        let is_connected = self.shared.client.borrow().is_some();
        let generation = lock(&self.shared.feed).attach(window, channel, is_connected);
        if let Some(generation) = generation {
            self.shared.prime(generation);
        }
    }

    /// Asks the daemon to stop every account and exit, then waits until it has. The link
    /// stays down afterwards unless the request fails.
    pub(crate) async fn stop_daemon(&self) -> Result<(), ApiError> {
        self.shared.stays_down.store(true, Ordering::SeqCst);
        let outcome = self.shared.stop_daemon().await;
        if outcome.is_err() {
            self.shared.stays_down.store(false, Ordering::SeqCst);
        }
        outcome
    }

    /// Connects again after `stop_daemon`, which starts the daemon again: for when the app
    /// stopped it to quit and then could not. Windows updates never need it: they stop the
    /// daemon only once the setup program runs.
    #[cfg_attr(all(windows, not(test)), allow(dead_code))]
    pub(crate) fn resume(&self) {
        self.shared.stays_down.store(false, Ordering::SeqCst);
        self.start();
    }
}

impl Shared {
    async fn client(&self) -> Result<Arc<Client>, ApiError> {
        let mut client = self.client.subscribe();
        let mut state = self.state.subscribe();
        let wait = async {
            loop {
                if let Some(client) = client.borrow_and_update().clone() {
                    return Ok(client);
                }
                match &*state.borrow_and_update() {
                    ConnectionState::Connecting | ConnectionState::Connected => {}
                    ConnectionState::Reconnecting | ConnectionState::WaitingForKeychain => {
                        return Err(ApiError::disconnected());
                    }
                    ConnectionState::Incompatible { daemon_version } => {
                        return Err(incompatible(daemon_version));
                    }
                }
                tokio::select! {
                    _ = client.changed() => {}
                    _ = state.changed() => {}
                }
            }
        };
        tokio::time::timeout(FIRST_CONNECTION_WAIT, wait)
            .await
            .unwrap_or_else(|_elapsed| Err(ApiError::disconnected()))
    }

    fn connected(&self, client: Arc<Client>) {
        let welcome = client.welcome().clone();
        self.client.send_replace(Some(client));
        self.state.send_replace(ConnectionState::Connected);
        self.notify(LinkEvent::Connected(&welcome));
    }

    fn disconnected(&self) {
        self.client.send_replace(None);
        lock(&self.feed).disconnected();
        self.state.send_replace(ConnectionState::Reconnecting);
        self.notify(LinkEvent::Disconnected);
    }

    fn set_state(&self, state: ConnectionState) {
        self.state.send_if_modified(|current| {
            let is_changed = *current != state;
            *current = state;
            is_changed
        });
    }

    fn stays_down(&self) -> bool {
        self.stays_down.load(Ordering::SeqCst)
    }

    fn dispatch(self: &Arc<Self>, event: &Event) {
        if self.is_remote && forward::event_kept_from_remote(event) {
            return;
        }
        // What the shell alone follows stays out of the pages.
        if !matches!(
            event,
            Event::PluginWindowsChanged(_) | Event::DeskNoticesChanged(_)
        ) {
            self.deliver(event);
        }
        self.notify(LinkEvent::Daemon(event));
    }

    fn deliver(self: &Arc<Self>, event: &Event) {
        match serde_json::to_string(event) {
            Ok(json) => {
                let reprime = lock(&self.feed).deliver(event, &json.into());
                for generation in reprime {
                    self.prime(generation);
                }
            }
            Err(error) => tracing::error!(%error, "could not encode an event for the windows"),
        }
    }

    fn notify(&self, event: LinkEvent<'_>) {
        for listener in lock(&self.listeners).iter() {
            listener(event);
        }
    }

    /// Sends a fresh snapshot to a window that subscribed while the link was already up.
    fn prime(self: &Arc<Self>, generation: u64) {
        let shared = Arc::clone(self);
        tauri::async_runtime::spawn(async move {
            let snapshot = match shared.client().await {
                Ok(client) => client.call::<method::SystemSnapshot>(()).await,
                Err(error) => Err(error),
            };
            let mut feed = lock(&shared.feed);
            match snapshot {
                Ok(snapshot) => feed.primed(generation, &snapshot),
                Err(error) => {
                    tracing::debug!(code = %error.code, "could not prime an event feed");
                    feed.priming_failed(generation);
                }
            }
        });
    }

    async fn stop_daemon(&self) -> Result<(), ApiError> {
        // One on another computer keeps that computer's accounts running.
        if self.is_remote {
            tracing::info!("leaving the background service on the other computer running");
            return Ok(());
        }
        // A development build attached to the installed app's service leaves it running.
        if cfg!(debug_assertions)
            && matches!(cm_platform::profile_from_env(), Ok(cm_model::Profile::Prod))
        {
            return Ok(());
        }
        let Some(client) = self.client.borrow().clone() else {
            return Err(ApiError::disconnected());
        };
        client
            .call::<method::SystemShutdown>(ShutdownParams { force: true })
            .await?;
        drop(client);
        // The daemon answers first, then stops the accounts and closes every connection.
        let mut state = self.state.subscribe();
        let stopped = state.wait_for(|state| *state != ConnectionState::Connected);
        match tokio::time::timeout(DAEMON_STOP_WAIT, stopped).await {
            Ok(_) => Ok(()),
            Err(_elapsed) => Err(ApiError::new(
                ErrorCode::Busy,
                "the background service did not stop in time",
            )),
        }
    }
}

fn incompatible(daemon_version: &str) -> ApiError {
    ApiError::new(
        ErrorCode::IncompatibleVersion,
        "a background service of another version is running accounts",
    )
    .with_param("daemonVersion", daemon_version)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every critical section leaves its data consistent, so a panic elsewhere can't corrupt it.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests;
