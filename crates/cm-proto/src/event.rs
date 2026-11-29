//! Events pushed to subscribed clients. Each carries a whole entity, never a diff, so a
//! duplicated or reordered event is harmless.

use std::collections::BTreeMap;

use cm_model::{FolderId, InstanceId, Preferences, Proxy, ProxyId, SessionId};
use serde::{Deserialize, Serialize};

use crate::auth::AuthStatus;
use crate::chat_host::ChatHost;
use crate::components::ComponentInfo;
use crate::delivery::DeliveryUpdate;
use crate::feedback::{ClaudeFeedbackSummary, FeedbackProgress};
use crate::login::{LoginFinished, LoginRequest};
use crate::proxy::ProxyHealthChanged;
use crate::remote::{PairingView, RemoteStatus};
use crate::status::{BootPhase, InstanceStatus, SessionInfo};
use crate::team::{HostAgent, TeamJob, TeamSettings};
use crate::traffic::TrafficSample;
use crate::update::UpdateStatus;
use crate::view::{FolderView, InstanceView, Snapshot};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(tag = "event", content = "data")]
pub enum Event {
    /// The complete state; first event after subscribing, and again after falling behind.
    #[serde(rename = "snapshot")]
    Snapshot(Box<Snapshot>),
    #[serde(rename = "instance.changed")]
    InstanceChanged(Box<InstanceView>),
    #[serde(rename = "instance.removed")]
    InstanceRemoved(Removed<InstanceId>),
    #[serde(rename = "instance.status")]
    InstanceStatus(Box<StatusChanged>),
    #[serde(rename = "instance.progress")]
    InstanceProgress(Progress),
    /// A running account's network traffic, once a second; a last one at 0/0 when it stops.
    #[serde(rename = "instance.traffic")]
    InstanceTraffic(TrafficSample),
    #[serde(rename = "session.opened")]
    SessionOpened(SessionInfo),
    #[serde(rename = "session.closed")]
    SessionClosed(SessionClosed),
    #[serde(rename = "proxy.changed")]
    ProxyChanged(Proxy),
    #[serde(rename = "proxy.removed")]
    ProxyRemoved(Removed<ProxyId>),
    /// An account's connections through its proxy started or stopped working.
    #[serde(rename = "proxy.health")]
    ProxyHealth(ProxyHealthChanged),
    #[serde(rename = "folder.changed")]
    FolderChanged(FolderView),
    #[serde(rename = "folder.removed")]
    FolderRemoved(Removed<FolderId>),
    #[serde(rename = "prefs.changed")]
    PrefsChanged(Preferences),
    /// Installed, removed, or progress while installing (at most four a second).
    #[serde(rename = "component.changed")]
    ComponentChanged(ComponentInfo),
    /// Claude Code asked to open a sign-in page.
    #[serde(rename = "login.requested")]
    LoginRequested(LoginRequest),
    #[serde(rename = "login.finished")]
    LoginFinished(LoginFinished),
    #[serde(rename = "browser.status")]
    BrowserStatus(crate::BrowserStatus),
    #[serde(rename = "notice")]
    Notice(Notice),
    /// Signing in or out, the connection to the server, or the profile changed.
    #[serde(rename = "auth.changed")]
    AuthChanged(Box<AuthStatus>),
    /// A check, a download's progress (at most four a second), or the required state changed.
    #[serde(rename = "update.changed")]
    UpdateChanged(Box<UpdateStatus>),
    /// An account's conversation titles or pins changed; carries the account's whole list.
    #[serde(rename = "conversations.labels")]
    ConversationLabelsChanged(crate::ConversationLabels),
    /// An account's conversation list changed: a conversation came, went or was retitled, a
    /// project was arranged or a sub-session linked; clients read `conversations.index` again.
    #[serde(rename = "conversations.indexChanged")]
    ConversationIndexChanged(crate::ConversationIndexChanged),
    /// An account's collaboration setting changed.
    #[serde(rename = "team.changed")]
    TeamChanged(TeamSettings),
    /// A task changed state or progressed.
    #[serde(rename = "team.job")]
    TeamJob(Box<TeamJob>),
    /// What a running task added to its transcript, a few times a second at most.
    #[serde(rename = "team.jobEvents")]
    TeamJobEvents(Box<crate::team_live::TeamJobEvents>),
    /// A task was deleted.
    #[serde(rename = "team.jobRemoved")]
    TeamJobRemoved(Removed<String>),
    /// Every notification waiting for a conversation, whenever one comes or goes.
    #[serde(rename = "team.notifications")]
    TeamNotifications(Vec<crate::team_notify::TeamNotification>),
    /// A background acceptance run started, ended or holds.
    #[serde(rename = "team.acceptance")]
    TeamAcceptance(Box<crate::team_orders::TeamAcceptance>),
    /// The workers that take no new tasks for now, whenever a rest starts or ends early.
    #[serde(rename = "team.rests")]
    TeamRests(Vec<crate::team_orders::TeamWorkerRest>),
    /// The usage of the accounts that take tasks, whenever a reading changes what it shows.
    #[serde(rename = "team.quota")]
    TeamQuota(Vec<crate::team_quota::TeamAccountQuota>),
    /// The registered agents on this computer changed; carries the whole list.
    #[serde(rename = "team.agents")]
    TeamAgents(Vec<HostAgent>),
    /// A task's handoff pack changed (a member's checkpoint, or a derived update).
    #[serde(rename = "team.handoff")]
    TeamHandoff(Box<crate::teams_work::TeamHandoff>),
    /// A role-based team was made or changed: its settings, roles or members (whole).
    #[serde(rename = "teams.changed")]
    TeamsChanged(Box<crate::teams::Team>),
    /// A team was deleted.
    #[serde(rename = "teams.removed")]
    TeamsRemoved(Removed<String>),
    /// A team's memory changed.
    #[serde(rename = "teams.memory")]
    TeamsMemory(Box<crate::teams::TeamMemory>),
    /// Every member as the scheduler sees it, whenever one's state, usage or load changes
    /// what it shows; at most once a second.
    #[serde(rename = "teams.workers")]
    TeamsWorkers(Vec<crate::teams_work::TeamWorkerView>),
    /// Lines a team's activity feed just added.
    #[serde(rename = "teams.activity")]
    TeamsActivity(Box<crate::teams_goals::TeamActivityBatch>),
    /// A goal (a main conversation) started, changed lead, state or title.
    #[serde(rename = "teams.goal")]
    TeamsGoal(Box<crate::teams_goals::TeamGoal>),
    /// Every worker's profile, whenever one changes (`teams.setProfile`, an account or agent
    /// added, removed or changed).
    #[serde(rename = "teams.profiles")]
    TeamsProfiles(Vec<crate::teams_profiles::TeamWorkerProfile>),
    /// A suggestion card was made, applied, dismissed or became obsolete.
    #[serde(rename = "teams.suggestion")]
    TeamsSuggestion(Box<crate::teams_suggestions::TeamSuggestion>),
    /// A goal's integration branch changed: a task queued, merged or stopped, checks ran, it
    /// landed (`docs/team-dispatch.md`).
    #[serde(rename = "teams.integration")]
    TeamsIntegration(Box<crate::teams_integration::TeamIntegration>),
    /// A goal's acceptance matrix was set, removed (no cells) or ran (`docs/team-dispatch.md`
    /// 〈驗收矩陣〉).
    #[serde(rename = "teams.goalMatrix")]
    TeamsGoalMatrix(Box<crate::teams_matrix::TeamGoalMatrix>),
    /// A registered SSH server was added, changed or removed; carries the whole list.
    #[serde(rename = "sshServer.changed")]
    SshServersChanged(Vec<crate::SshServer>),
    /// An account copy the company delivered is downloading, importing, imported or failed.
    #[serde(rename = "delivery.changed")]
    DeliveryChanged(Box<DeliveryUpdate>),
    /// An account export, inspection or import named by its client moves along.
    #[serde(rename = "account.archive.progress")]
    AccountArchiveProgress(Box<crate::AccountArchiveProgress>),
    /// A bug report or suggestion is being packed or sent.
    #[serde(rename = "feedback.progress")]
    FeedbackProgress(FeedbackProgress),
    /// An account's Claude sent a report by itself with the built-in `cm-feedback` tool.
    #[serde(rename = "feedback.claudeSent")]
    FeedbackClaudeSent(Box<ClaudeFeedbackSummary>),
    /// An account's Claude published, changed or removed a share page; the list is read again
    /// with `sharePage.list`.
    #[serde(rename = "sharePage.changed")]
    SharePagesChanged,
    /// A chat host was created, or its `record`, a role's state or its viewers changed.
    #[serde(rename = "chatHost.changed")]
    ChatHostChanged(Box<ChatHost>),
    /// A chat host ended for good: `chatHost.end`, its account deleted, or left unattached.
    #[serde(rename = "chatHost.removed")]
    ChatHostRemoved(Removed<String>),
    /// Anything in phone remote control changed: the switch, the relay connection, a phone (its
    /// presence, session, name or switches), the pairing under way, or keeping awake.
    #[serde(rename = "remote.changed")]
    RemoteChanged(Box<RemoteStatus>),
    /// Adding a phone moved along; `remote.changed` follows with the same pairing.
    #[serde(rename = "remote.pairing")]
    RemotePairing(Box<PairingView>),
    /// An open conversation's list entry, whole: at once when it comes to need the person,
    /// else at most once a second for each conversation (`docs/daemon-chat/stage2.md`).
    #[serde(rename = "chat.listChanged")]
    ChatListChanged(Box<crate::chat::ChatListChanged>),
    /// A live conversation's running tasks, whole (`docs/protocol.md`, 背景任務): at once when
    /// one starts or ends, else at most every [`crate::RUNNING_TASKS_EVERY`].
    #[serde(rename = "chat.tasks")]
    ChatTasks(Box<crate::chat_tasks::ChatRunningTasks>),
    #[serde(rename = "daemon.stopping")]
    DaemonStopping,
}

impl Event {
    /// The account an event is about, for per-account subscriptions.
    pub fn instance(&self) -> Option<InstanceId> {
        match self {
            Self::InstanceChanged(view) => Some(view.instance.id),
            Self::InstanceRemoved(removed) => Some(removed.id),
            Self::InstanceStatus(change) => Some(change.instance),
            Self::InstanceProgress(progress) => Some(progress.instance),
            Self::InstanceTraffic(sample) => Some(sample.instance),
            Self::SessionOpened(session) => Some(session.instance),
            Self::SessionClosed(closed) => Some(closed.instance),
            Self::Notice(notice) => notice.instance,
            Self::ProxyHealth(change) => Some(change.instance),
            Self::LoginRequested(request) => Some(request.instance),
            Self::LoginFinished(finished) => Some(finished.instance),
            Self::BrowserStatus(status) => Some(status.instance),
            Self::TeamChanged(settings) => Some(settings.instance),
            Self::ConversationLabelsChanged(labels) => Some(labels.instance),
            Self::ConversationIndexChanged(changed) => Some(changed.instance),
            Self::FeedbackClaudeSent(sent) => Some(sent.instance),
            Self::ChatHostChanged(host) => Some(host.instance),
            Self::ChatListChanged(changed) => {
                Some(InstanceId::from(changed.entry.chat.instance.as_uuid()))
            }
            Self::ChatTasks(changed) => Some(InstanceId::from(changed.chat.instance.as_uuid())),
            Self::Snapshot(_)
            | Self::ProxyChanged(_)
            | Self::ProxyRemoved(_)
            | Self::FolderChanged(_)
            | Self::FolderRemoved(_)
            | Self::PrefsChanged(_)
            | Self::ComponentChanged(_)
            | Self::AuthChanged(_)
            | Self::UpdateChanged(_)
            // A task concerns two accounts.
            | Self::TeamJob(_)
            | Self::TeamJobEvents(_)
            | Self::TeamJobRemoved(_)
            | Self::TeamNotifications(_)
            | Self::TeamAcceptance(_)
            | Self::TeamRests(_)
            | Self::TeamQuota(_)
            | Self::TeamAgents(_)
            | Self::TeamHandoff(_)
            // A team spans several accounts.
            | Self::TeamsChanged(_)
            | Self::TeamsRemoved(_)
            | Self::TeamsMemory(_)
            | Self::TeamsWorkers(_)
            | Self::TeamsActivity(_)
            | Self::TeamsGoal(_)
            | Self::TeamsProfiles(_)
            | Self::TeamsSuggestion(_)
            | Self::TeamsIntegration(_)
            | Self::TeamsGoalMatrix(_)
            | Self::SshServersChanged(_)
            | Self::DeliveryChanged(_)
            | Self::FeedbackProgress(_)
            | Self::AccountArchiveProgress(_)
            | Self::SharePagesChanged
            | Self::RemoteChanged(_)
            | Self::RemotePairing(_)
            // Only its id is left.
            | Self::ChatHostRemoved(_)
            | Self::DaemonStopping => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Removed<Id> {
    pub id: Id,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct StatusChanged {
    pub instance: InstanceId,
    pub status: InstanceStatus,
}

/// Progress within a boot phase, such as a download.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub instance: InstanceId,
    pub phase: BootPhase,
    pub percent: Option<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct SessionClosed {
    pub instance: InstanceId,
    pub session: SessionId,
}

/// Something worth telling the user that is not the answer to a request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "camelCase")]
pub struct Notice {
    pub code: NoticeCode,
    #[serde(default)]
    pub instance: Option<InstanceId>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub params: BTreeMap<String, String>,
}

impl Notice {
    pub fn new(code: NoticeCode, instance: Option<InstanceId>) -> Self {
        Self {
            code,
            instance,
            params: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
#[serde(rename_all = "snake_case")]
pub enum NoticeCode {
    /// The previous daemon stopped unexpectedly; all accounts were stopped.
    DaemonRecovered,
    /// The previous daemon was replaced by an updated one while accounts ran; they stopped.
    DaemonUpdated,
    /// The daemon is shutting down; sessions are ending.
    DaemonStopping,
    /// The account is stopping; its sessions are ending.
    InstanceStopping,
    /// An account stopped after being idle.
    IdleStopped,
    /// Installing Claude Code inside an account failed; `params.detail` says why.
    SetupFailed,
    /// The git guard took configuration that would make git run a program out of a shared
    /// repository: `params.id` (for `guard.restore`), `folder`, `repo`, `path`, `keys`,
    /// `account`.
    GitConfigReverted,
    /// The git guard moved hooks out of a shared repository: `params.id`, `folder`, `repo`,
    /// `path` (the hooks folder), `hooks`, `account`.
    GitHookQuarantined,
    /// The git guard moved away a `.git` file or link that pointed elsewhere: `params.id`,
    /// `folder`, `repo`, `path`, `target`, `account`.
    GitLinkQuarantined,
    /// The git guard could not undo a change; git must not be run there until it is checked:
    /// `params.folder`, `repo`, `path`, `detail`, `account`.
    GitGuardFailed,
    /// More changes were handled than are announced one by one: `params.folder`, `count`,
    /// `account`. `guard.list` has them all.
    GitGuardThrottled,
    /// The account may no longer run, so it stopped: `params.reason` is the error code saying
    /// why (`auth_required`: nobody is signed in to Claude Manager any more;
    /// `account_copy_restricted`: the account is a copy of a company seat this user may not
    /// run). Sessions that end because of it end with this code.
    AccessEnded,
    /// The account's browser is using most of its memory limit; if it keeps growing, its
    /// largest page is stopped, or the browser is closed.
    BrowserMemoryWarning,
    /// The account's browser went over its memory limit, so its largest page was stopped.
    BrowserMemoryPageStopped,
    /// The account's browser went over its memory limit, so it was closed; its data is kept.
    BrowserMemoryClosed,
    /// This Mac has almost used up the files it can have open at once (`kern.maxfiles`), so
    /// agents on it start no new tasks until it falls back: `params.percent`, `open`, `limit`,
    /// `resumeBelow` (the percent it carries on under) and `programs` (the names of the programs
    /// holding the most, one per line). Sent once per peak.
    OpenFilesLow,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn events_are_adjacently_tagged() {
        let id = InstanceId::generate();
        let event = Event::InstanceRemoved(Removed { id });
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({"event": "instance.removed", "data": {"id": id}})
        );
        assert_eq!(event.instance(), Some(id));
        assert_eq!(
            serde_json::to_value(Event::DaemonStopping).unwrap(),
            json!({"event": "daemon.stopping"})
        );
        let notice = Event::Notice(Notice::new(NoticeCode::IdleStopped, Some(id)));
        assert_eq!(
            serde_json::to_value(&notice).unwrap(),
            json!({"event": "notice", "data": {"code": "idle_stopped", "instance": id}})
        );
    }

    #[test]
    fn traffic_samples_name_their_account() {
        let id = InstanceId::generate();
        let event = Event::InstanceTraffic(TrafficSample {
            instance: id,
            up: 1200,
            down: 48_000,
            sent: 5_000_000_000,
            received: 7,
        });
        assert_eq!(
            serde_json::to_value(&event).unwrap(),
            json!({"event": "instance.traffic", "data": {
                "instance": id, "up": 1200, "down": 48_000, "sent": 5_000_000_000_u64, "received": 7
            }})
        );
        assert_eq!(event.instance(), Some(id));
    }

    #[test]
    fn chat_host_events_belong_to_the_hosts_account() {
        let instance = InstanceId::generate();
        let host = crate::ChatHost {
            id: "h1".into(),
            instance,
            cwd: "/Users/me/app".into(),
            record: crate::ChatRecord(json!({"v": 1})),
            revision: 0,
            app_version: "0.1.41".into(),
            state: crate::ChatHostState::Live,
            terminal: None,
            bridge: None,
            engine: cm_model::ChatEngine::App,
            chat: None,
            recovery: None,
        };
        let changed = Event::ChatHostChanged(Box::new(host));
        assert_eq!(changed.instance(), Some(instance));
        let wire = serde_json::to_value(&changed).unwrap();
        assert_eq!(wire["event"], "chatHost.changed");
        assert_eq!(wire["data"]["record"], json!({"v": 1}));
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), changed);
        let removed = Event::ChatHostRemoved(Removed { id: "h1".into() });
        assert_eq!(
            serde_json::to_value(&removed).unwrap(),
            json!({"event": "chatHost.removed", "data": {"id": "h1"}})
        );
        assert_eq!(removed.instance(), None);
    }

    #[test]
    fn remote_events_belong_to_no_account() {
        let since: jiff::Timestamp = "2026-11-21T10:00:00Z".parse().unwrap();
        let status = RemoteStatus {
            is_enabled: true,
            link: crate::RemoteLink {
                state: crate::RemoteLinkState::Idle,
                retry_at: None,
                since,
                reason: Some(crate::RemoteLinkReason::NoPhones),
            },
            phones: Vec::new(),
            pairing: Some(PairingView::Expired),
            is_keeping_awake: false,
            phone_limit: 5,
            notices: Vec::new(),
        };
        let changed = Event::RemoteChanged(Box::new(status));
        assert_eq!(changed.instance(), None);
        let wire = serde_json::to_value(&changed).unwrap();
        assert_eq!(wire["event"], "remote.changed");
        assert_eq!(wire["data"]["link"]["state"], "idle");
        assert_eq!(wire["data"]["pairing"], json!({"state": "expired"}));
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), changed);

        let pairing = Event::RemotePairing(Box::new(PairingView::Waiting { expires_at: since }));
        assert_eq!(pairing.instance(), None);
        assert_eq!(
            serde_json::to_value(&pairing).unwrap(),
            json!({
                "event": "remote.pairing",
                "data": {"state": "waiting", "expiresAt": "2026-11-21T10:00:00Z"},
            })
        );
    }

    #[test]
    fn browser_memory_notices_use_snake_case_codes() {
        for (code, name) in [
            (NoticeCode::BrowserMemoryWarning, "browser_memory_warning"),
            (
                NoticeCode::BrowserMemoryPageStopped,
                "browser_memory_page_stopped",
            ),
            (NoticeCode::BrowserMemoryClosed, "browser_memory_closed"),
        ] {
            assert_eq!(serde_json::to_value(code).unwrap(), json!(name));
        }
    }
}

#[cfg(test)]
mod chat_tests {
    use serde_json::json;

    use super::*;
    use crate::chat::{ChatListChanged, ChatListEntry, ChatRef, ConversationState};

    #[test]
    fn list_changes_belong_to_the_conversations_account() {
        let instance = InstanceId::generate();
        let entry = ChatListEntry {
            chat: ChatRef {
                instance: instance.as_uuid().into(),
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            title: "Fix auth".into(),
            project: "app".into(),
            worktree: None,
            updated_at: "2026-11-21T08:00:00Z".parse().unwrap(),
            state: ConversationState::Replying,
            need: None,
            is_unseen: false,
            is_linux_only: false,
            parent: None,
            is_headless: false,
            previous: Vec::new(),
        };
        let changed = Event::ChatListChanged(Box::new(ChatListChanged { entry }));
        assert_eq!(changed.instance(), Some(instance));
        let wire = serde_json::to_value(&changed).unwrap();
        assert_eq!(wire["event"], "chat.listChanged");
        assert_eq!(wire["data"]["entry"]["state"], json!("replying"));
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), changed);
    }

    #[test]
    fn running_tasks_belong_to_the_conversations_account() {
        let instance = InstanceId::generate();
        let changed = Event::ChatTasks(Box::new(crate::ChatRunningTasks {
            chat: ChatRef {
                instance: instance.as_uuid().into(),
                session: "33333333-2222-4333-8444-555555555555".into(),
            },
            tasks: Vec::new(),
        }));
        assert_eq!(changed.instance(), Some(instance));
        let wire = serde_json::to_value(&changed).unwrap();
        assert_eq!(wire["event"], "chat.tasks");
        assert_eq!(wire["data"]["tasks"], json!([]));
        assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), changed);
    }
}
