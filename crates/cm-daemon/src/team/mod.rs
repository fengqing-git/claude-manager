//! Account collaboration (`docs/delegation.md`): a main account hands tasks to the accounts
//! and the agents on this computer the user listed, through the built-in MCP server `team`
//! that the daemon serves itself. Each task gets a branch and worktree in the shared
//! repository; an account runs `claude -p` in its Linux, an agent runs on this computer. The
//! report comes back to the main account.

mod acceptance;
mod account;
mod account_models;
mod agents;
mod areas;
mod audit;
mod board;
mod budget;
mod cause;
mod checks;
mod clean;
mod continuing;
mod converse;
mod delegate;
pub(crate) mod dispatch;
mod escalation;
mod finish;
mod folders;
mod git;
mod handlers;
mod handover;
mod input;
mod inspect;
mod integration;
mod jobs;
mod leftovers;
mod lifecycle;
mod limits;
mod lines;
mod links;
mod linux;
mod listing;
mod live;
mod matrix;
mod models;
mod naming;
mod note;
mod notify;
mod orders;
mod outcomes;
mod output;
mod prompt;
mod questions;
mod quota;
mod recovery;
mod remove;
mod report;
mod review;
pub(crate) mod roles;
mod runner;
mod scheduler;
mod server;
mod share;
mod sign_in;
mod spawn;
mod stream;
mod sub_sessions;
mod supervise;
mod task;
#[cfg(test)]
pub(crate) mod testing;
#[cfg(test)]
mod tests;
mod tools;
mod uncommitted;
mod watchdog;
mod worktrees;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cm_model::{InstanceId, Language};
use cm_proto::TeamJob;
use cm_store::TeamSettingsRecord;
use jiff::Timestamp;
use tokio::sync::watch;
use tokio_util::task::TaskTracker;

pub(crate) use self::acceptance::follow as review_in_background;
pub(crate) use self::agents::Computer;
use self::board::{Board, Entry};
pub(crate) use self::cause::says_signed_out;
#[allow(
    unused_imports,
    reason = "part C's 監工 runs read limit messages with them"
)]
pub(crate) use self::cause::{limit_until, limit_window, reset_time as limit_reset};
pub(crate) use self::checks::{projects, review_policy, set_project, set_review_policy, set_risk};
pub(crate) use self::handlers::{
    add_agent, add_image, adopt, agent_catalog, agent_options, agents, cancel, check_agent, clean,
    delete, detect_agents, get, jobs, notifications, notified, pause, remove_agent, reply, report,
    resume, set, steer, transcript, update_agent,
};
use self::limits::RateLimit;
pub(crate) use self::linux::{Accounts, Linux};
pub(crate) use self::notify::task_tools::{
    ALLOW_RULE as TASK_ALLOW_RULE, SERVER_NAME as TASK_SERVER_NAME,
    SERVER_PREFIX as TASK_SERVER_PREFIX, serve as serve_task, server_token as task_server_token,
};
pub(crate) use self::orders::handlers::{
    accept, acceptances, create, end_rest, history, move_task, quota, reassign, rests, retry,
    send_back, set_factory, update, watching,
};
pub(crate) use self::questions::answer;
pub(crate) use self::quota::{SessionLimit, UsageWindow};
pub(crate) use self::roles::lead::{
    LEAD_SERVER_PREFIX, LeadAdmission, LeadCaller, serve as serve_lead,
};
#[allow(
    unused_imports,
    reason = "part C (crate::lead) implements the gate and makes server ids"
)]
pub(crate) use self::roles::lead::{LeadGate, lead_server};
pub(crate) use self::server::serve;
pub(crate) use self::sub_sessions::SubSessionGuard;
use self::sub_sessions::SubSessions;
use crate::events::EventBus;
use crate::store_handle::StoreHandle;

/// The MCP server's id; it is never in `mcp.list`.
pub(crate) const SERVER_ID: &str = "builtin:team";
/// The same server as Claude Manager's plugin for Claude Desktop's Code tab (桌面版)
/// connects it: the conversation calling is in Claude Desktop, where Claude Manager cannot
/// type (`docs/delegation.md`〈從桌面版派工〉). Linux's word, as the caller is: it only ever
/// makes Claude Manager more careful with that conversation.
pub(crate) const DESKTOP_SERVER_ID: &str = "builtin:team/desktop";
/// The name Claude Code knows it by: its tools are `mcp__team__…`, and
/// `mcp__plugin_cm-desktop_team__…` in Claude Desktop's Code tab.
pub(crate) const SERVER_NAME: &str = "team";
pub(crate) const ALLOW_RULE: &str = "mcp__team";

/// Whether `server` names the `team` server for a conversation in Claude Desktop (`true`) or
/// in any other session (`false`); `None` for another server.
pub(crate) fn desktop_of(server: &str) -> Option<bool> {
    match server {
        SERVER_ID => Some(false),
        DESKTOP_SERVER_ID => Some(true),
        _ => None,
    }
}

/// The language the user chose for the app, for what the app shows of tasks.
pub(crate) type LanguageFn = Box<dyn Fn() -> Language + Send + Sync>;

pub(crate) struct Team {
    store: StoreHandle,
    events: EventBus,
    /// `instances/`: each main account's reports and call log go in its folder.
    instances: PathBuf,
    linux: Arc<dyn Linux>,
    /// Where agents run.
    computer: Arc<Computer>,
    language: LanguageFn,
    board: Mutex<Board>,
    /// Bumped whenever a task changes, for `wait`.
    changes: watch::Sender<u64>,
    rate: Mutex<RateLimit>,
    /// Accounts that ran a task since their Linux last started, with when that was.
    helped: Mutex<HashMap<InstanceId, Option<Timestamp>>>,
    /// What the last check of each agent found.
    agent_problems: Mutex<HashMap<String, Option<agents::Problem>>>,
    /// The models each agent program offered, by kind and program, and when it said so.
    agent_options: Mutex<HashMap<(String, PathBuf), agents::options::Offered>>,
    /// Accounts whose Claude Code is being asked for its models now.
    asking_accounts: Mutex<std::collections::HashSet<InstanceId>>,
    /// Sub-sessions Claude opened in each account, while they are open.
    sub_sessions: Arc<SubSessions>,
    runs: TaskTracker,
    /// Task records are written one at a time, each with the latest state.
    saving: tokio::sync::Mutex<()>,
    /// What tasks did and said, and the user's messages to them.
    live: live::Live,
    /// Which runs may write to their main account now.
    task_grants: notify::task_tools::Grants,
    /// Conversations the app's windows show now.
    watching: Mutex<orders::watch::Watching>,
    /// Background acceptance runs, by conversation.
    acceptances: Mutex<HashMap<String, cm_proto::TeamAcceptance>>,
    /// Wakes the scheduler: something changed that may let a waiting task start.
    wake: tokio::sync::Notify,
    /// Reviews of finished tasks in conversations nobody has open.
    acceptance: acceptance::Acceptance,
    backfills: notify::parent::Backfills,
    /// One scheduling pass at a time.
    scheduling: tokio::sync::Mutex<()>,
    /// Runs each main account's tasks started in the last minute.
    starts: Mutex<RateLimit>,
    /// Workers resting after runs that failed at once.
    rests: Mutex<scheduler::Rests>,
    /// Accounts that take no run for now, as the app was last told (`scheduler/health.rs`).
    holds: Mutex<HashMap<InstanceId, cm_proto::TeamRestReason>>,
    /// What each account that takes tasks has left of its usage.
    quota: Mutex<quota::QuotaBook>,
    probes: Mutex<quota::Probes>,
    /// This Mac is close to its limit of open files: agents on it start no new runs.
    agents_held: AtomicBool,
    /// Worktrees being made, one at a time per repository.
    worktrees: worktrees::Worktrees,
    /// Role-based teams: their directory, activity feeds, handoff packs and tools.
    roles: roles::State,
    /// Goals' integration branches and merge queues (`docs/team-dispatch.md`, part A2).
    integration: integration::Integrations,
    is_closing: AtomicBool,
    /// New work may still be handed out the old way (an account's own 協作): never in the
    /// app since teams replaced it (`docs/role-teams.md`, decision of 2026-11-27), only in tests
    /// of the runs it shares with teams. Old tasks finish either way.
    old_work: AtomicBool,
}

impl std::fmt::Debug for Team {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Team").finish_non_exhaustive()
    }
}

impl Team {
    pub(crate) fn new(
        store: StoreHandle,
        events: EventBus,
        instances: PathBuf,
        linux: Arc<dyn Linux>,
        computer: Arc<Computer>,
        language: LanguageFn,
    ) -> Arc<Self> {
        Arc::new(Self {
            store,
            events,
            instances,
            linux,
            computer,
            language,
            board: Mutex::default(),
            changes: watch::Sender::new(0),
            rate: Mutex::default(),
            helped: Mutex::default(),
            agent_problems: Mutex::default(),
            agent_options: Mutex::default(),
            asking_accounts: Mutex::default(),
            sub_sessions: Arc::default(),
            runs: TaskTracker::new(),
            saving: tokio::sync::Mutex::new(()),
            live: live::Live::default(),
            task_grants: notify::task_tools::Grants::default(),
            watching: Mutex::default(),
            acceptances: Mutex::default(),
            wake: tokio::sync::Notify::new(),
            acceptance: acceptance::Acceptance::default(),
            backfills: notify::parent::Backfills::default(),
            scheduling: tokio::sync::Mutex::new(()),
            starts: Mutex::default(),
            rests: Mutex::default(),
            holds: Mutex::default(),
            quota: Mutex::default(),
            probes: Mutex::default(),
            agents_held: AtomicBool::new(false),
            worktrees: worktrees::Worktrees::default(),
            roles: roles::State::default(),
            integration: integration::Integrations::default(),
            is_closing: AtomicBool::new(false),
            old_work: AtomicBool::new(cfg!(test)),
        })
    }

    fn board(&self) -> MutexGuard<'_, Board> {
        self.board.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The task as clients see it.
    fn view(&self, entry: &Entry) -> TeamJob {
        entry.view((self.language)())
    }

    fn is_closing(&self) -> bool {
        self.is_closing.load(Ordering::Acquire)
    }

    async fn settings(&self, instance: InstanceId) -> Result<TeamSettingsRecord, String> {
        self.store
            .call(move |store| store.team_settings(instance))
            .await
            .map_err(|error| {
                tracing::warn!(%instance, code = %error.code, "cannot read the collaboration setting");
                "Claude Manager could not read its collaboration setting".to_owned()
            })
    }

    /// Whether the account's Claude Code may use the team tools now: collaboration is on with
    /// someone listed, and the account is not itself working on a task for another account.
    pub(crate) async fn admits(&self, instance: InstanceId) -> Result<(), String> {
        self.admits_leader(instance).await?;
        if self.board().is_helping(instance) {
            return Err(
                "this account is working on a task for another account, so it cannot hand tasks on"
                    .into(),
            );
        }
        if self.has_helped(instance) {
            return Err(
                "this account ran a task for another account since its Linux last \
                 started, and what that task left running could use these tools; restart the \
                 account to hand tasks on again"
                    .into(),
            );
        }
        Ok(())
    }

    /// Notes that `helper`'s Linux runs a task from now on.
    fn mark_helper(&self, helper: InstanceId) {
        let since = self.linux.running_since(helper);
        self.helped
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(helper, since);
    }

    /// Whether `account`'s Linux has run a task since it last started. A restart clears it.
    fn has_helped(&self, account: InstanceId) -> bool {
        let mut helped = self.helped.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(marked) = helped.get(&account) else {
            return false;
        };
        if *marked == self.linux.running_since(account) {
            return true;
        }
        helped.remove(&account);
        false
    }

    /// Whether new work may still be handed out the old way; see `old_work`.
    pub(crate) fn allows_old_work(&self) -> bool {
        self.old_work.load(Ordering::Relaxed)
    }

    /// Lets tests of the `fake` build hand out new work the old way, as before teams.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn allow_old_work(&self) {
        self.old_work.store(true, Ordering::Relaxed);
    }

    /// Collaboration is on for the account, with someone listed.
    async fn admits_leader(&self, instance: InstanceId) -> Result<(), String> {
        let settings = self.settings(instance).await?;
        if !has_someone(&settings) {
            return Err("handing tasks to other accounts is turned off for this account".into());
        }
        // Once its collaboration became a team, only to finish its old tasks.
        self.keeps_old_tools(instance).await
    }

    /// How much `leader` may do at once, from its own limit and whom it may hand tasks to;
    /// the automatic limits when that cannot be read.
    async fn caps(&self, leader: InstanceId) -> limits::Caps {
        let read = self
            .store
            .call(move |store| {
                Ok((
                    store.team_settings(leader)?,
                    store.list_host_agents()?,
                    store.list_instances()?,
                ))
            })
            .await;
        let Ok((settings, agents, instances)) = read else {
            return limits::caps(None, [], []);
        };
        let limit_of = |account: InstanceId| {
            instances
                .iter()
                .find(|instance| instance.id == account)
                .and_then(|instance| instance.task_limit)
        };
        limits::caps(
            limit_of(leader),
            settings.helpers.iter().map(|helper| limit_of(*helper)),
            agents
                .iter()
                .filter(|agent| settings.agents.contains(&agent.id))
                .map(|agent| agent.concurrency),
        )
    }

    /// Counts a sub-session Claude opened in `account` for as long as the guard lives.
    pub(crate) fn open_sub_session(&self, account: InstanceId) -> SubSessionGuard {
        self.sub_sessions.open(account)
    }

    /// The sub-sessions open in `account`. Tests of the fake build only.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn sub_session_count(&self, account: InstanceId) -> usize {
        self.sub_sessions.count(account)
    }

    /// Calls `name` of the `team` tools as `leader`'s Claude Code would, working in `cwd`
    /// (a path on this computer) in conversation `session`. Tests of the fake build only.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) async fn call_tool_as(
        self: &Arc<Self>,
        leader: InstanceId,
        cwd: PathBuf,
        session: Option<String>,
        name: &str,
        arguments: serde_json::Value,
    ) -> serde_json::Value {
        let process = session.map(|session| crate::mcp::HubCaller {
            pid: std::process::id(),
            session: Some(session.to_ascii_lowercase()),
        });
        let caller = delegate::Caller::new(leader, cwd, process);
        tools::call(self, &caller, name, arguments).await
    }

    /// Calls `name` as the Claude Code process `caller` would through a connection to
    /// `server` (one of the `team` server's ids), working in `cwd`; `None` for another
    /// server. Tests of the fake build only.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) async fn call_tool_through(
        self: &Arc<Self>,
        leader: InstanceId,
        server: &str,
        cwd: PathBuf,
        caller: crate::mcp::HubCaller,
        name: &str,
        arguments: serde_json::Value,
    ) -> Option<serde_json::Value> {
        let is_desktop = desktop_of(server)?;
        let caller = delegate::Caller::new(leader, cwd, Some(caller)).in_desktop(is_desktop);
        Some(tools::call(self, &caller, name, arguments).await)
    }

    /// What a connection to `server` (one of the `team` server's ids) is told the tools are.
    /// Tests of the fake build only.
    #[cfg(all(feature = "fake", unix))]
    pub(crate) fn tool_definitions_through(server: &str) -> Option<serde_json::Value> {
        Some(tools::definitions(desktop_of(server)?))
    }

    /// Whether a new session of the account gets the team tools at all.
    pub(crate) async fn is_leader(&self, instance: InstanceId) -> bool {
        self.settings(instance)
            .await
            .is_ok_and(|settings| has_someone(&settings))
            && self.keeps_old_tools(instance).await.is_ok()
    }
}

/// On, with an account or an agent to hand tasks to.
fn has_someone(settings: &TeamSettingsRecord) -> bool {
    settings.enabled && !(settings.helpers.is_empty() && settings.agents.is_empty())
}
