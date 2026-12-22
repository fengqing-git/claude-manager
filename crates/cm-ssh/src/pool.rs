//! Connections kept per server and reused across calls: least-loaded selection, a new
//! connection once every one has `max_channels` open, dead ones dropped, idle ones closed.

use std::collections::HashMap;
use std::future::Future;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use crate::connection::Connection;
use crate::error::Error;
use crate::route::{ConnectOptions, Route};

/// Longest wait for a liveness check on a connection that has been quiet for a while.
const PING_TIMEOUT: Duration = Duration::from_secs(5);
const SWEEP_EVERY: Duration = Duration::from_secs(30);
/// How often one call connects, should its key be forgotten each time while it does.
const MAX_STARTS: usize = 3;

#[derive(Debug, Clone)]
pub struct PoolOptions {
    /// A connection with no channel open for this long is closed.
    pub idle: Duration,
    /// Connections per key.
    pub max_connections: usize,
    /// Channels per connection before another connection is opened (OpenSSH allows 10).
    pub max_channels: usize,
    pub connect: ConnectOptions,
}

impl Default for PoolOptions {
    fn default() -> Self {
        Self {
            idle: Duration::from_secs(600),
            max_connections: 8,
            max_channels: 8,
            connect: ConnectOptions::default(),
        }
    }
}

#[derive(Clone)]
pub struct Pool {
    shared: Arc<Shared>,
}

struct Shared {
    options: PoolOptions,
    keys: Mutex<HashMap<String, Arc<KeyState>>>,
    is_sweeping: AtomicBool,
}

#[derive(Default)]
struct KeyState {
    connections: Mutex<Vec<Connection>>,
    /// Held while opening, so concurrent callers share new connections instead of each
    /// opening one.
    opening: tokio::sync::Mutex<()>,
}

impl std::fmt::Debug for Pool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let keys = self.shared.keys.lock().map(|keys| keys.len()).unwrap_or(0);
        formatter
            .debug_struct("Pool")
            .field("options", &self.shared.options)
            .field("keys", &keys)
            .finish()
    }
}

impl Pool {
    pub fn new(options: PoolOptions) -> Self {
        let pool = Self {
            shared: Arc::new(Shared {
                options,
                keys: Mutex::new(HashMap::new()),
                is_sweeping: AtomicBool::new(false),
            }),
        };
        if tokio::runtime::Handle::try_current().is_ok() {
            pool.start_sweeper();
        }
        pool
    }

    /// The least-loaded live connection for `key`, or a new one: the route is only built then,
    /// and again when `key` is forgotten while the connection is being made. `route` is told
    /// whether `key` was forgotten since this call began.
    pub async fn get<F, Fut>(&self, key: &str, route: F) -> Result<Connection, Error>
    where
        F: Fn(bool) -> Fut,
        Fut: Future<Output = Result<Route, Error>>,
    {
        self.start_sweeper();
        for start in 0..MAX_STARTS {
            let state = self.state(key);
            if let Some(connection) = self.pick(&state).await {
                return Ok(connection);
            }
            let _opening = state.opening.lock().await;
            if !self.is_current(key, &state) {
                continue;
            }
            // Someone else may have opened one while we waited.
            if let Some(connection) = self.pick(&state).await {
                return Ok(connection);
            }
            let route = route(start > 0).await?;
            match Connection::open(&route, &self.shared.options.connect).await {
                Ok((connection, _)) if self.keep(key, &state, &connection) => {
                    return Ok(connection);
                }
                Err(error) if self.is_current(key, &state) => return Err(error),
                _ => tracing::debug!("connecting again: the settings changed meanwhile"),
            }
        }
        Err(Error::Closed)
    }

    /// Up to `count` distinct connections for a parallel transfer; missing ones open
    /// concurrently. Returns fewer when some cannot be opened but at least one works.
    pub async fn get_many<F, Fut>(
        &self,
        key: &str,
        count: usize,
        route: F,
    ) -> Result<Vec<Connection>, Error>
    where
        F: Fn(bool) -> Fut,
        Fut: Future<Output = Result<Route, Error>>,
    {
        self.start_sweeper();
        let count = count.clamp(1, self.shared.options.max_connections.max(1));
        for start in 0..MAX_STARTS {
            let state = self.state(key);
            let _opening = state.opening.lock().await;
            if !self.is_current(key, &state) {
                continue;
            }
            let mut chosen = self.live(&state).await;
            chosen.sort_by_key(Connection::open_channels);
            chosen.truncate(count);
            if chosen.len() == count {
                return Ok(chosen);
            }
            let route = route(start > 0).await?;
            let options = &self.shared.options.connect;
            let opens = (chosen.len()..count).map(|_| Connection::open(&route, options));
            let mut first_error = None;
            for result in futures::future::join_all(opens).await {
                match result {
                    Ok((connection, _)) => {
                        if self.keep(key, &state, &connection) {
                            chosen.push(connection);
                        }
                    }
                    Err(error) => {
                        tracing::debug!(%error, "extra pooled connection failed");
                        first_error.get_or_insert(error);
                    }
                }
            }
            if !self.is_current(key, &state) {
                tracing::debug!("connecting again: the settings changed meanwhile");
                continue;
            }
            return match first_error {
                Some(error) if chosen.is_empty() => Err(error),
                _ => Ok(chosen),
            };
        }
        Err(Error::Closed)
    }

    /// Closes every connection for `key` (settings changed or the server was removed).
    pub fn forget(&self, key: &str) {
        let Some(state) = lock(&self.shared.keys).remove(key) else {
            return;
        };
        let connections = std::mem::take(&mut *lock(&state.connections));
        close_all(connections);
    }

    /// Live connections for `key`.
    pub fn connections(&self, key: &str) -> usize {
        let Some(state) = lock(&self.shared.keys).get(key).cloned() else {
            return 0;
        };
        let mut connections = lock(&state.connections);
        connections.retain(|connection| !connection.is_closed());
        connections.len()
    }

    fn state(&self, key: &str) -> Arc<KeyState> {
        Arc::clone(lock(&self.shared.keys).entry(key.to_owned()).or_default())
    }

    /// Whether `key` was not forgotten since `state` was taken for it.
    fn is_current(&self, key: &str, state: &Arc<KeyState>) -> bool {
        is_kept(&lock(&self.shared.keys), key, state)
    }

    /// Adds a new connection to `state`. One whose key was forgotten while it was being made
    /// goes the old way: it is closed instead, and the answer is no.
    fn keep(&self, key: &str, state: &Arc<KeyState>, connection: &Connection) -> bool {
        // Held over both steps: `forget` either came before or finds the connection.
        let keys = lock(&self.shared.keys);
        let is_current = is_kept(&keys, key, state);
        if is_current {
            lock(&state.connections).push(connection.clone());
        }
        drop(keys);
        if !is_current {
            close_all(vec![connection.clone()]);
        }
        is_current
    }

    /// The least-loaded connection with a free channel, checking a quiet one is still alive.
    async fn pick(&self, state: &KeyState) -> Option<Connection> {
        let options = &self.shared.options;
        loop {
            let candidate = {
                let mut connections = lock(&state.connections);
                connections.retain(|connection| !connection.is_closed());
                let least = connections
                    .iter()
                    .min_by_key(|connection| connection.open_channels())
                    .cloned()?;
                let is_full = least.open_channels() >= options.max_channels;
                if is_full && connections.len() < options.max_connections {
                    return None;
                }
                least
            };
            if !needs_check(&candidate, options.connect.keepalive) || is_alive(&candidate).await {
                // Handed out now: the idle sweep must not close it before its first channel.
                candidate.touch();
                return Some(candidate);
            }
            tracing::debug!("dropping a pooled connection that stopped answering");
            remove(state, &candidate);
            close_all(vec![candidate]);
        }
    }

    async fn live(&self, state: &KeyState) -> Vec<Connection> {
        let candidates = {
            let mut connections = lock(&state.connections);
            connections.retain(|connection| !connection.is_closed());
            connections.clone()
        };
        let keepalive = self.shared.options.connect.keepalive;
        let mut live = Vec::with_capacity(candidates.len());
        for candidate in candidates {
            if !needs_check(&candidate, keepalive) || is_alive(&candidate).await {
                candidate.touch();
                live.push(candidate);
            } else {
                remove(state, &candidate);
                close_all(vec![candidate]);
            }
        }
        live
    }

    fn start_sweeper(&self) {
        if self.shared.is_sweeping.swap(true, Ordering::AcqRel) {
            return;
        }
        let shared = Arc::downgrade(&self.shared);
        let every = SWEEP_EVERY
            .min(self.shared.options.idle / 2)
            .max(Duration::from_millis(10));
        tokio::spawn(sweep(shared, every));
    }
}

async fn sweep(shared: Weak<Shared>, every: Duration) {
    let mut ticker = tokio::time::interval(every);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        ticker.tick().await;
        let Some(shared) = shared.upgrade() else {
            return;
        };
        let idle = shared.options.idle;
        let mut expired = Vec::new();
        let mut keys = lock(&shared.keys);
        keys.retain(|_, state| {
            let mut connections = lock(&state.connections);
            connections.retain(|connection| {
                let is_expired = connection.is_closed()
                    || (connection.open_channels() == 0 && connection.idle_for() >= idle);
                if is_expired {
                    expired.push(connection.clone());
                }
                !is_expired
            });
            !connections.is_empty() || Arc::strong_count(state) > 1
        });
        drop(keys);
        close_all(expired);
    }
}

/// A connection nothing used for a while may have died silently (sleep, network change)
/// before keepalives noticed; one with channels open is watched by those channels.
fn needs_check(connection: &Connection, quiet: Duration) -> bool {
    connection.open_channels() == 0 && connection.idle_for() >= quiet
}

async fn is_alive(connection: &Connection) -> bool {
    let is_alive = matches!(
        tokio::time::timeout(PING_TIMEOUT, connection.ping()).await,
        Ok(Ok(()))
    ) && !connection.is_closed();
    if is_alive {
        connection.touch();
    }
    is_alive
}

fn is_kept(keys: &HashMap<String, Arc<KeyState>>, key: &str, state: &Arc<KeyState>) -> bool {
    keys.get(key)
        .is_some_and(|current| Arc::ptr_eq(current, state))
}

fn remove(state: &KeyState, connection: &Connection) {
    lock(&state.connections).retain(|other| !other.same_as(connection));
}

fn close_all(connections: Vec<Connection>) {
    if connections.is_empty() {
        return;
    }
    if let Ok(runtime) = tokio::runtime::Handle::try_current() {
        runtime.spawn(async move {
            for connection in connections {
                connection.disconnect().await;
            }
        });
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    // The guarded data stays consistent even if a holder panicked: every update is one call.
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}
