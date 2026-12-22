//! SSH servers the user registers once (`docs/ssh-servers.md`): their settings and secrets,
//! the `sshServer.*` methods, the pooled connections to them, the app's terminals, and the
//! built-in MCP server `ssh` through which authorized accounts' Claude uses them.

mod activity;
mod auth;
mod errors;
mod handlers;
mod import;
mod install;
mod keychain;
mod limits;
mod platforms;
mod probe;
#[cfg(test)]
mod route_tests;
mod routes;
mod terminal;
mod tools;
mod validate;
mod views;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};
use std::time::Duration;

use cm_model::{InstanceId, ProxyId, SshServerId};
use cm_platform::SecretStore;
use cm_proto::{ApiError, ErrorCode, Event, SshServerActivity};
use cm_store::{SshRouteRecord, SshServerRecord};

use self::activity::{Kind, Work};
use self::keychain::Keychain;
use self::routes::Refusal;
pub(crate) use self::terminal::serve as serve_terminal;
pub(crate) use self::tools::{Caller, Forwarded, serve};
use self::views::Loaded;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// The MCP server's id; it is never in `mcp.list`.
pub(crate) const SERVER_ID: &str = "builtin:ssh";
/// The name Claude Code knows it by: its tools are `mcp__ssh__…`.
pub(crate) const SERVER_NAME: &str = "ssh";
pub(crate) const ALLOW_RULE: &str = "mcp__ssh";
/// Forwarded ports are listened for in Linux under ids with this prefix.
pub(crate) const FORWARD_PREFIX: &str = "ssh-forward:";

/// Connections stay open this long without use.
const IDLE: Duration = Duration::from_secs(10 * 60);

pub(crate) struct SshServers {
    store: StoreHandle,
    keychain: Keychain,
    events: EventBus,
    /// `instances/`: each account's call log goes in its folder.
    instances: PathBuf,
    /// Whose `~/.ssh/config` is imported.
    home: PathBuf,
    pool: cm_ssh::Pool,
    work: Work,
    limits: Mutex<HashMap<InstanceId, Arc<limits::Account>>>,
    forwards: tools::ForwardRegistry,
    /// The pool keys each server's connections were opened under.
    keys: Mutex<HashMap<SshServerId, Vec<String>>>,
    /// What each pool key's server runs, as its connections found out.
    platforms: Mutex<HashMap<String, cm_ssh::Platform>>,
    /// Database changes with their keychain writes, one at a time.
    mutation: tokio::sync::Mutex<()>,
    /// For the folder rules of the moment; bound when the daemon starts.
    daemon: OnceLock<Weak<crate::daemon::Daemon>>,
    /// Runs the proxies the SOCKS5 client cannot dial itself; unset in tests.
    proxy_cores: std::sync::OnceLock<Arc<crate::proxy_core::ProxyCores>>,
}

impl std::fmt::Debug for SshServers {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("SshServers").finish_non_exhaustive()
    }
}

impl SshServers {
    pub(crate) fn new(
        store: StoreHandle,
        secrets: Arc<dyn SecretStore>,
        events: EventBus,
        instances: PathBuf,
        home: PathBuf,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            keychain: Keychain::new(secrets),
            events,
            instances,
            home,
            pool: cm_ssh::Pool::new(cm_ssh::PoolOptions {
                idle: IDLE,
                max_connections: 8,
                max_channels: 8,
                connect: cm_ssh::ConnectOptions::default(),
            }),
            work: Work::default(),
            limits: Mutex::default(),
            forwards: tools::ForwardRegistry::default(),
            keys: Mutex::default(),
            platforms: Mutex::default(),
            mutation: tokio::sync::Mutex::new(()),
            daemon: OnceLock::new(),
            proxy_cores: std::sync::OnceLock::new(),
        })
    }

    pub(crate) fn bind_daemon(&self, daemon: Weak<crate::daemon::Daemon>) {
        let _ = self.daemon.set(daemon);
    }

    pub(crate) fn bind_proxy_cores(&self, cores: Arc<crate::proxy_core::ProxyCores>) {
        let _ = self.proxy_cores.set(cores);
    }

    /// The folder rules now, to keep transfers out of Claude Manager's own folders. Without a
    /// daemon (only in tests) nothing is protected.
    fn folder_rules(&self) -> cm_platform::FolderRules {
        self.daemon.get().and_then(Weak::upgrade).map_or_else(
            || cm_platform::FolderRules::new(PathBuf::new(), []),
            |daemon| daemon.folder_rules(),
        )
    }

    /// Covers database changes and their keychain writes or deletions, including reset.
    pub(crate) async fn mutation(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.mutation.lock().await
    }

    async fn load(&self) -> Result<Loaded, ApiError> {
        self.store
            .call(|store| {
                Ok(Loaded {
                    servers: store.list_ssh_servers()?,
                    access: store.ssh_server_access()?,
                })
            })
            .await
    }

    /// Tells clients the whole list, as it is now.
    async fn changed(&self) {
        match self.load().await {
            Ok(loaded) => self
                .events
                .publish(Event::SshServersChanged(loaded.views())),
            Err(error) => {
                tracing::warn!(code = %error.code, "could not read the SSH servers to announce a change");
            }
        }
    }

    /// A connection to `server` from the pool, opening one with its stored sign-in when
    /// needed. Settings changes give the server a new key, so old connections are never
    /// reused for new settings.
    async fn connection(
        &self,
        server: &SshServerRecord,
        servers: &[SshServerRecord],
    ) -> Result<cm_ssh::Connection, Failure> {
        self.work.touch(server.id);
        self.pooled(server, servers).await
    }

    /// [`Self::connection`] without counting as use.
    async fn pooled(
        &self,
        server: &SshServerRecord,
        servers: &[SshServerRecord],
    ) -> Result<cm_ssh::Connection, Failure> {
        let refusal = Mutex::new(None);
        let opened = self
            .pool
            .get(&self.key(server), |is_again| {
                self.pool_route(server, servers, is_again, &refusal)
            })
            .await;
        if let Ok(connection) = &opened {
            self.remember_platform(server, connection.platform());
        }
        opened.map_err(
            |error| match refusal.into_inner().unwrap_or_else(PoisonError::into_inner) {
                Some(refused) => Failure::Refused(refused),
                None => Failure::Ssh(Box::new(error)),
            },
        )
    }

    /// [`Self::route_now`] for the pool, which only knows `cm_ssh` errors: what refused it is
    /// left in `refusal`.
    async fn pool_route(
        &self,
        server: &SshServerRecord,
        servers: &[SshServerRecord],
        is_again: bool,
        refusal: &Mutex<Option<Refusal>>,
    ) -> Result<cm_ssh::Route, cm_ssh::Error> {
        let route = self.route_now(server, servers, is_again).await;
        route.map_err(|refused| {
            let error = refused_error(&refused);
            *refusal.lock().unwrap_or_else(PoisonError::into_inner) = Some(refused);
            error
        })
    }

    /// [`Self::saved_route`], for each time the pool connects for one call. At first it is the
    /// way as the call knows it, though that be out of date: what runs on a server whose
    /// settings changed is ended with those it was started with. The pool connects again when a
    /// change let go of its connections meanwhile: a changed proxy is taken as it is now, while
    /// a server on the way that changed makes `server` and `servers` out of date.
    async fn route_now(
        &self,
        server: &SshServerRecord,
        servers: &[SshServerRecord],
        is_again: bool,
    ) -> Result<cm_ssh::Route, Refusal> {
        if is_again {
            let loaded = self.load().await.map_err(Refusal::from_api)?;
            let is_same = loaded.server(server.id) == Some(server)
                && validate::jumps(server, &loaded.servers).ok()
                    == validate::jumps(server, servers).ok();
            if !is_same {
                return Err(Refusal::from_api(ApiError::new(
                    ErrorCode::Busy,
                    "the server's settings changed meanwhile; try again",
                )));
            }
            // The change that let go of the connections forgot their key too.
            self.key(server);
        }
        self.saved_route(server, servers).await
    }

    /// Up to `count` distinct pooled connections, for a parallel transfer.
    async fn connections(
        &self,
        server: &SshServerRecord,
        servers: &[SshServerRecord],
        count: usize,
    ) -> Result<Vec<cm_ssh::Connection>, Failure> {
        self.work.touch(server.id);
        let refusal = Mutex::new(None);
        let opened = self
            .pool
            .get_many(&self.key(server), count, |is_again| {
                self.pool_route(server, servers, is_again, &refusal)
            })
            .await;
        if let Some(connection) = opened.as_ref().ok().and_then(|opened| opened.first()) {
            self.remember_platform(server, connection.platform());
        }
        opened.map_err(
            |error| match refusal.into_inner().unwrap_or_else(PoisonError::into_inner) {
                Some(refused) => Failure::Refused(refused),
                None => Failure::Ssh(Box::new(error)),
            },
        )
    }

    /// The pool key for `server`'s current settings, remembered so that every connection
    /// a server ever had can be closed.
    fn key(&self, server: &SshServerRecord) -> String {
        let key = pool_key(server);
        let mut keys = self.keys.lock().unwrap_or_else(PoisonError::into_inner);
        let known = keys.entry(server.id).or_default();
        if !known.contains(&key) {
            known.push(key.clone());
        }
        key
    }

    /// Closes the pooled connections of `servers` and ends what runs on them.
    fn forget(&self, servers: &[SshServerId]) {
        for server in servers {
            self.close_connections(*server);
            self.work.end(*server, None);
        }
    }

    fn close_connections(&self, server: SshServerId) {
        let keys = self
            .keys
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&server)
            .unwrap_or_default();
        let mut platforms = self
            .platforms
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for key in keys {
            self.pool.forget(&key);
            platforms.remove(&key);
        }
    }

    /// Whether `instance`'s Claude may use at least one server, for new sessions.
    pub(crate) async fn admits(&self, instance: InstanceId) -> bool {
        self.store
            .call(|store| store.ssh_server_access())
            .await
            .is_ok_and(|access| access.iter().any(|(_, account)| *account == instance))
    }

    fn limits(&self, instance: InstanceId) -> Arc<limits::Account> {
        let mut limits = self.limits.lock().unwrap_or_else(PoisonError::into_inner);
        Arc::clone(limits.entry(instance).or_default())
    }

    /// What each server is doing now.
    pub(crate) async fn activity(&self) -> Result<Vec<SshServerActivity>, ApiError> {
        let loaded = self.load().await?;
        Ok(loaded
            .servers
            .iter()
            .map(|server| SshServerActivity {
                server: server.id,
                connections: u32::try_from(self.pool.connections(&self.key(server)))
                    .unwrap_or(u32::MAX),
                jobs: self.work.count(server.id, Kind::Job),
                transfers: self.work.count(server.id, Kind::Transfer),
                terminals: self.work.count(server.id, Kind::Terminal),
                forwards: self.work.forwards(Some(server.id), None),
                last_used_at: self.work.last_used(server.id),
            })
            .collect())
    }

    pub(crate) fn close_forward(&self, id: &str) -> Result<(), ApiError> {
        if self.work.close_forward(id) {
            tracing::info!(forward = id, "closed a forwarded port");
            Ok(())
        } else {
            Err(ApiError::not_found("forwarded port", id))
        }
    }

    /// An account was deleted: its access rows went with it; what its Claude ran ends.
    pub(crate) async fn account_removed(&self, instance: InstanceId) {
        let ended = self.work.end_account(instance);
        self.limits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(&instance);
        tracing::debug!(%instance, ended, "ended a deleted account's SSH work");
        self.changed().await;
    }

    /// `system.reset` erased these servers: their secrets go too.
    pub(crate) async fn erased(&self, servers: &[SshServerId]) {
        self.work.end_all();
        for server in servers {
            self.close_connections(*server);
            self.keychain.delete(*server).await;
            self.work.forget(*server);
        }
        self.limits
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clear();
        self.changed().await;
    }

    /// A proxy's settings changed: connections made through it close, and with them their
    /// hold on the proxy's old engine.
    pub(crate) async fn proxy_changed(&self, proxy: ProxyId) {
        let Ok(loaded) = self.load().await else {
            return;
        };
        let using: Vec<SshServerId> = loaded
            .servers
            .iter()
            .filter(|server| {
                validate::jumps(server, &loaded.servers)
                    .ok()
                    .and_then(|chain| chain.last().copied())
                    .unwrap_or(server)
                    .route
                    == SshRouteRecord::Proxy(proxy)
            })
            .map(|server| server.id)
            .collect();
        self.forget(&using);
    }

    /// The daemon stops: everything ends, connections close.
    pub(crate) fn shutdown(&self) {
        self.work.end_all();
    }
}

/// Why no connection could be had.
#[derive(Debug)]
pub(crate) enum Failure {
    /// Before connecting: a missing secret, an untrusted jump server…
    Refused(Refusal),
    Ssh(Box<cm_ssh::Error>),
}

impl Failure {
    pub(crate) fn api(&self, host: &str) -> ApiError {
        match self {
            Self::Refused(refused) => refused.api.clone(),
            Self::Ssh(error) => errors::api(error, host),
        }
    }

    pub(crate) fn text(&self, server: &str) -> String {
        match self {
            Self::Refused(refused) => refused.text.clone(),
            Self::Ssh(error) => errors::text(error, server),
        }
    }
}

/// Stands in for a refusal inside the pool, which only knows `cm_ssh` errors.
fn refused_error(refused: &Refusal) -> cm_ssh::Error {
    cm_ssh::Error::Io(std::io::Error::other(refused.text.clone()))
}

/// Pooled connections are shared by everything that uses the same settings.
fn pool_key(server: &SshServerRecord) -> String {
    format!("{}@{}", server.id, server.updated_at.as_millisecond())
}
