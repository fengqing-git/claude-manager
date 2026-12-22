//! What plugins may reach of the daemon (`docs/plugins.md`): every method of the table says
//! under which scope and public name, or that no plugin may; [`exposed_events`] says the same
//! of events.

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};

use crate::event::Event;
use crate::method;

/// A part of the API a plugin is granted when it is installed. Plugins name it in their manifest
/// by its wire name.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Scope {
    #[serde(rename = "accounts.read")]
    AccountsRead,
    #[serde(rename = "accounts.control")]
    AccountsControl,
    #[serde(rename = "chat.read")]
    ChatRead,
    #[serde(rename = "chat.send")]
    ChatSend,
    #[serde(rename = "crew.read")]
    CrewRead,
    #[serde(rename = "crew.write")]
    CrewWrite,
    #[serde(rename = "proxies")]
    Proxies,
    #[serde(rename = "folders")]
    Folders,
    #[serde(rename = "mcp")]
    Mcp,
    #[serde(rename = "ssh")]
    Ssh,
    #[serde(rename = "browser")]
    Browser,
    #[serde(rename = "sharePages")]
    SharePages,
    #[serde(rename = "settings")]
    Settings,
}

/// Whether a method only reads or also changes something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Read,
    Write,
}

/// The rate limit a plugin's call counts against.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RateGroup {
    /// Writes of [`Scope::ChatSend`], counted for each account.
    #[serde(rename = "chat.send")]
    ChatSend,
    /// Writes of [`Scope::AccountsControl`], counted for each account.
    #[serde(rename = "accounts.control")]
    AccountsControl,
    /// Every other write.
    #[serde(rename = "write")]
    Write,
    #[serde(rename = "read")]
    Read,
}

/// Whether plugins may call a method, and how.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    /// No plugin may, whoever published it.
    Never,
    /// Plugins granted `scope` may, by the public name `api`.
    Plugin {
        scope: Scope,
        access: Access,
        api: &'static str,
    },
}

impl Exposure {
    pub fn api(self) -> Option<&'static str> {
        match self {
            Self::Plugin { api, .. } => Some(api),
            Self::Never => None,
        }
    }

    pub fn scope(self) -> Option<Scope> {
        match self {
            Self::Plugin { scope, .. } => Some(scope),
            Self::Never => None,
        }
    }

    pub fn rate_group(self) -> Option<RateGroup> {
        let Self::Plugin { scope, access, api } = self else {
            return None;
        };
        Some(match (access, scope) {
            (Access::Read, _) => RateGroup::Read,
            (Access::Write, Scope::ChatSend) => RateGroup::ChatSend,
            (Access::Write, _) if SPENDS_USAGE.contains(&api) => RateGroup::ChatSend,
            (Access::Write, Scope::AccountsControl) => RateGroup::AccountsControl,
            (Access::Write, _) => RateGroup::Write,
        })
    }
}

/// Writes of the crew that have a member or 駕駛員 work, on the person's usage: counted as
/// messages to Claude are.
pub const SPENDS_USAGE: &[&str] = &[
    "crew.send",
    "crew.sendBack",
    "crew.moveTask",
    "crew.forkTask",
    "crew.batch",
    "crew.openGoal",
];

/// One method of the table, as plugins see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Exposed {
    /// Its name on the daemon's socket.
    pub method: &'static str,
    /// It turns its connection into a stream ([`method::Streaming`]).
    pub stream: bool,
    /// Its parameters' and result's Rust types, as written in the table.
    pub params: &'static str,
    pub output: &'static str,
    pub exposure: Exposure,
    /// Its `///` lines as written, each with the space after `///` and a newline after it;
    /// empty when it has none.
    pub docs: &'static str,
}

/// Every method: those of [`method::METHODS`], then those of [`method::STREAM_METHODS`], each
/// in the table's order.
pub fn exposed() -> &'static [Exposed] {
    static ALL: LazyLock<Vec<Exposed>> = LazyLock::new(|| {
        method::METHOD_EXPOSURES
            .iter()
            .chain(method::STREAM_EXPOSURES)
            .copied()
            .collect()
    });
    &ALL
}

pub fn by_method(method: &str) -> Option<&'static Exposed> {
    exposed().iter().find(|entry| entry.method == method)
}

/// The method plugins call by the public name `api`; `None` for a name no plugin may call.
pub fn by_api(api: &str) -> Option<&'static Exposed> {
    exposed()
        .iter()
        .find(|entry| entry.exposure.api() == Some(api))
}

/// Whether plugins hear an event, and by what name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventExposure {
    /// No plugin hears it.
    Never,
    /// Plugins granted `scope` hear it, by the public name `api`.
    Plugin { scope: Scope, api: &'static str },
}

impl EventExposure {
    pub fn api(self) -> Option<&'static str> {
        match self {
            Self::Plugin { api, .. } => Some(api),
            Self::Never => None,
        }
    }

    pub fn scope(self) -> Option<Scope> {
        match self {
            Self::Plugin { scope, .. } => Some(scope),
            Self::Never => None,
        }
    }
}

/// One event, as plugins see it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExposedEvent {
    /// Its name on the daemon's socket (`event`).
    pub event: &'static str,
    pub exposure: EventExposure,
}

/// The scope a plugin needs to hear `event`; `None` for events no plugin hears.
pub fn event_scope(event: &Event) -> Option<Scope> {
    event_exposure(event).scope()
}

/// The event plugins subscribe to by the public name `api`; `None` for a name no plugin hears.
pub fn event_by_api(api: &str) -> Option<&'static ExposedEvent> {
    exposed_events()
        .iter()
        .find(|entry| entry.exposure.api() == Some(api))
}

/// What an entry of the events table grants plugins.
macro_rules! event_exposure {
    (plugin($scope:ident, $api:literal)) => {
        EventExposure::Plugin {
            scope: Scope::$scope,
            api: $api,
        }
    };
    (never) => {
        EventExposure::Never
    };
}

/// Each event with its wire name and what it grants plugins: `plugin(<Scope>, "<public name>")`
/// or `never`.
macro_rules! events {
    (
        $(
            $variant:ident $(($payload:tt))? $name:literal:
                $exposure:ident $(($($argument:tt)*))?;
        )+
    ) => {
        /// Whether plugins hear `event`, and by what name.
        pub fn event_exposure(event: &Event) -> EventExposure {
            match event {
                $(Event::$variant $(($payload))? => {
                    event_exposure!($exposure $(($($argument)*))?)
                })+
            }
        }

        /// `event`'s name on the daemon's socket, such as `instance.changed`.
        pub fn event_name(event: &Event) -> &'static str {
            match event {
                $(Event::$variant $(($payload))? => $name,)+
            }
        }

        /// Every event, in the order of [`Event`].
        pub fn exposed_events() -> &'static [ExposedEvent] {
            const EVENTS: &[ExposedEvent] = &[$(ExposedEvent {
                event: $name,
                exposure: event_exposure!($exposure $(($($argument)*))?),
            }),+];
            EVENTS
        }
    };
}

events! {
    Snapshot(_) "snapshot": never;
    InstanceChanged(_) "instance.changed": plugin(AccountsRead, "accounts.changed");
    InstanceRemoved(_) "instance.removed": plugin(AccountsRead, "accounts.removed");
    InstanceStatus(_) "instance.status": plugin(AccountsRead, "accounts.status");
    InstanceProgress(_) "instance.progress": plugin(AccountsRead, "accounts.progress");
    InstanceTraffic(_) "instance.traffic": plugin(AccountsRead, "accounts.traffic");
    DiskMoveProgress(_) "instance.moveDisk.progress": never;
    DiskMoveEnded(_) "instance.moveDisk.ended": never;
    SessionOpened(_) "session.opened": plugin(AccountsRead, "accounts.sessionOpened");
    SessionClosed(_) "session.closed": plugin(AccountsRead, "accounts.sessionClosed");
    ProxyChanged(_) "proxy.changed": plugin(Proxies, "proxies.changed");
    ProxyRemoved(_) "proxy.removed": plugin(Proxies, "proxies.removed");
    ProxyHealth(_) "proxy.health": plugin(Proxies, "proxies.health");
    FolderChanged(_) "folder.changed": plugin(Folders, "folders.changed");
    FolderRemoved(_) "folder.removed": plugin(Folders, "folders.removed");
    PrefsChanged(_) "prefs.changed": plugin(Settings, "prefs.changed");
    DiskLocationsChanged(_) "diskLocation.changed": never;
    ComponentChanged(_) "component.changed": plugin(Settings, "components.changed");
    LoginRequested(_) "login.requested": never;
    LoginFinished(_) "login.finished": never;
    EngineAuthorization(_) "engine.authorization": never;
    EngineOffer(_) "engine.offer": never;
    ClaudeModelsChanged(_) "claude.modelsChanged": never;
    BrowserStatus(_) "browser.status": plugin(Browser, "browser.status");
    DesktopWanted(_) "desktop.wanted": never;
    GuestBrowser(_) "browser.guest": plugin(Browser, "browser.guest");
    Notice(_) "notice": never;
    AuthChanged(_) "auth.changed": never;
    UpdateChanged(_) "update.changed": never;
    ConversationLabelsChanged(_) "conversations.labels":
        plugin(ChatRead, "conversations.labels");
    ConversationIndexChanged(_) "conversations.indexChanged":
        plugin(ChatRead, "conversations.indexChanged");
    TeamAgents(_) "team.agents": never;
    CrewProject(_) "crew.project": plugin(CrewRead, "crew.project");
    CrewProjectRemoved(_) "crew.projectRemoved": plugin(CrewRead, "crew.projectRemoved");
    CrewHandbook(_) "crew.handbook": plugin(CrewRead, "crew.handbook");
    CrewWorkers(_) "crew.workers": plugin(CrewRead, "crew.workers");
    CrewGoal(_) "crew.goal": plugin(CrewRead, "crew.goal");
    CrewTask(_) "crew.task": plugin(CrewRead, "crew.task");
    CrewTaskEvents(_) "crew.taskEvents": never;
    CrewLineup(_) "crew.lineup": plugin(CrewRead, "crew.lineup");
    CrewPauseState(_) "crew.pauseState": plugin(CrewRead, "crew.pauseState");
    CrewWatch(_) "crew.watch": plugin(CrewRead, "crew.watch");
    CrewJob(_) "crew.job": never;
    CrewInbox(_) "crew.inbox": plugin(CrewRead, "crew.inbox");
    CrewBoard(_) "crew.board": never;
    SshServersChanged(_) "sshServer.changed": plugin(Ssh, "sshServers.changed");
    DeliveryChanged(_) "delivery.changed": plugin(AccountsRead, "delivery.changed");
    AccountArchiveProgress(_) "account.archive.progress": never;
    FeedbackProgress(_) "feedback.progress": never;
    FeedbackClaudeSent(_) "feedback.claudeSent": never;
    SharePagesChanged "sharePage.changed": plugin(SharePages, "sharePages.changed");
    ChatHostChanged(_) "chatHost.changed": never;
    ChatHostRemoved(_) "chatHost.removed": never;
    RemoteChanged(_) "remote.changed": never;
    RemotePairing(_) "remote.pairing": never;
    ChatListChanged(_) "chat.listChanged": plugin(ChatRead, "chats.listChanged");
    ChatTasks(_) "chat.tasks": never;
    StoreChanged(_) "store.changed": never;
    PluginsChanged(_) "plugin.changed": never;
    PluginProgress(_) "plugin.progress": never;
    PluginUiMessage(_) "plugin.uiMessage": never;
    PluginUiOpen(_) "plugin.uiOpen": never;
    PluginWindowsChanged(_) "plugin.windowsChanged": never;
    PluginNotified(_) "plugin.notified": never;
    PluginGrantsChanged(_) "plugin.grantsChanged": never;
    PluginDevChanged(_) "plugin.devChanged": never;
    DeskNoticesChanged(_) "deskNotice.changed": never;
    VoicePartial(_) "voice.partial": never;
    VoicePolishing(_) "voice.polishing": never;
    DaemonStopping "daemon.stopping": never;
}

#[cfg(test)]
#[path = "plugin_api_tests.rs"]
mod tests;
