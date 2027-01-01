//! What plugins reach of the daemon. Behind a trait so that the gate and the channel can be
//! tested without a whole daemon.

use std::sync::{Arc, Weak};

use async_trait::async_trait;
use cm_model::{Appearance, InstanceId};
use cm_plugin_channel::host::ColorScheme;
use cm_plugin_channel::official::BackendToken;
use cm_proto::{ClientKind, ErrorCode, Event, PluginActor, Request, ResponseBody};
use serde_json::Value;
use tokio::sync::broadcast;

use super::{backend_token, errors};
use crate::chat::handlers::ChatConnection;
use crate::client_knows::ClientKnows;
use crate::connection::ConnectionId;
use crate::crew::asker::{Asker, asking};
use crate::daemon::Daemon;
use crate::remote::handlers as remote;

/// A plugin as the daemon's methods see it: a client of its own kind, never the person or the
/// app's windows; what it does in the crew is recorded as its own, by `plugin`.
pub(crate) struct Caller {
    pub(crate) connection: ConnectionId,
    pub(crate) chat: ChatConnection,
    /// The plugin as installed: its id, the name its hello says and its manifest's name.
    pub(crate) plugin: Arc<PluginActor>,
    /// Cancelled once the run of the plugin these calls came from has ended.
    pub(crate) ended: tokio_util::sync::CancellationToken,
}

impl Caller {
    pub(crate) fn new(plugin: PluginActor) -> Self {
        let plugin = Arc::new(plugin);
        let ended = tokio_util::sync::CancellationToken::new();
        Self {
            connection: ConnectionId::next(),
            chat: ChatConnection::plugin(Arc::clone(&plugin), ended.clone()),
            plugin,
            ended,
        }
    }
}

#[async_trait]
pub(crate) trait Host: Send + Sync + 'static {
    /// The account `reference` names, found as the daemon's methods find it.
    async fn account(&self, reference: &str) -> Result<InstanceId, cm_proto::ApiError>;

    /// Answers `method` for `caller` the way it answers the app.
    async fn dispatch(
        &self,
        caller: &Caller,
        method: &str,
        params: Value,
    ) -> Result<Value, cm_proto::ApiError>;

    fn events(&self) -> broadcast::Receiver<Event>;

    /// Tells the app's clients `event`.
    fn publish(&self, event: Event);

    /// The language the app shows, such as `zh-TW`.
    fn language(&self) -> String;

    /// Ends the conversations the plugin `id` opened: its program stopped, for whatever reason.
    async fn end_conversations(&self, _id: &str) {}

    /// Whether a conversation the plugin `id` opened, and still has, is at work.
    fn has_busy_conversation(&self, _id: &str) -> bool {
        false
    }

    /// Light or dark, as the person set the app, or as the system shows apps when the app
    /// follows it.
    async fn theme(&self) -> ColorScheme;

    /// A new token of the account server's for the plugin called `slug` in the store.
    async fn backend_token(&self, slug: &str) -> Result<BackendToken, cm_plugin_channel::ApiError>;
}

/// The running daemon.
pub(crate) struct DaemonHost {
    daemon: Weak<Daemon>,
}

impl DaemonHost {
    pub(crate) fn new(daemon: &Arc<Daemon>) -> Self {
        Self {
            daemon: Arc::downgrade(daemon),
        }
    }

    fn daemon(&self) -> Result<Arc<Daemon>, cm_proto::ApiError> {
        self.daemon
            .upgrade()
            .ok_or_else(|| cm_proto::ApiError::new(ErrorCode::Busy, "the daemon is stopping"))
    }
}

#[async_trait]
impl Host for DaemonHost {
    async fn account(&self, reference: &str) -> Result<InstanceId, cm_proto::ApiError> {
        let daemon = self.daemon()?;
        crate::resolve::instance(&daemon, reference)
            .await
            .map(|instance| instance.id)
    }

    async fn dispatch(
        &self,
        caller: &Caller,
        method: &str,
        params: Value,
    ) -> Result<Value, cm_proto::ApiError> {
        let daemon = self.daemon()?;
        let request = Request {
            id: 0,
            method: method.to_owned(),
            params,
        };
        // The one way plugins reach the daemon's methods: whatever they do in the crew is
        // theirs from here on (`crew::asker`).
        let response = asking(
            Asker::Plugin(Arc::clone(&caller.plugin)),
            crate::dispatch::dispatch(
                &daemon,
                request,
                remote::Caller {
                    client: ClientKind::Plugin,
                    connection: caller.connection,
                    is_local: true,
                    knows: ClientKnows::ALL,
                },
                cm_proto::VERSION,
                &caller.chat,
            ),
        )
        .await;
        match response.body {
            ResponseBody::Result(value) => Ok(value),
            ResponseBody::Error(error) => Err(error),
        }
    }

    fn events(&self) -> broadcast::Receiver<Event> {
        match self.daemon.upgrade() {
            Some(daemon) => daemon.events.subscribe(),
            // A receiver whose sender is gone: it ends at once.
            None => broadcast::channel(1).1,
        }
    }

    fn publish(&self, event: Event) {
        if let Some(daemon) = self.daemon.upgrade() {
            daemon.events.publish(event);
        }
    }

    async fn theme(&self) -> ColorScheme {
        let appearance = self.daemon.upgrade().map_or(Appearance::System, |daemon| {
            daemon.preferences.borrow().appearance
        });
        let dark = match appearance {
            Appearance::Light => false,
            Appearance::Dark => true,
            Appearance::System => tokio::task::spawn_blocking(cm_platform::system_prefers_dark)
                .await
                .unwrap_or(false),
        };
        if dark {
            ColorScheme::Dark
        } else {
            ColorScheme::Light
        }
    }

    async fn end_conversations(&self, id: &str) {
        if let Some(daemon) = self.daemon.upgrade() {
            daemon.chat.stop_plugin(id).await;
        }
    }

    fn has_busy_conversation(&self, id: &str) -> bool {
        self.daemon
            .upgrade()
            .is_some_and(|daemon| daemon.chat.is_busy_for(id))
    }

    async fn backend_token(&self, slug: &str) -> Result<BackendToken, cm_plugin_channel::ApiError> {
        let daemon = self.daemon().map_err(errors::from_daemon)?;
        backend_token::issue(&daemon.auth, slug).await
    }

    fn language(&self) -> String {
        let Some(daemon) = self.daemon.upgrade() else {
            return "en".to_owned();
        };
        let preference = daemon.preferences.borrow().language;
        let language = preference.resolve(cm_platform::system_locale().as_deref());
        serde_json::to_value(language)
            .ok()
            .and_then(|value| value.as_str().map(str::to_owned))
            .unwrap_or_else(|| "en".to_owned())
    }
}
