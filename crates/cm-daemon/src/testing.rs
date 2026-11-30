//! Hooks for tests of the `fake` build, reaching what only an account's Linux reaches in a real
//! run. Not in release builds; Unix only, where the stand-in for Linux runs.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError, Weak};

use cm_model::InstanceId;
use serde_json::Value;

use crate::daemon::Daemon;
use crate::mcp::builtin_rpc::Tools;

pub use crate::chat::current::{ChatNow, QueuedWhole, WaitingCard};
pub use crate::chat::probe::{
    BRIDGE_LOADER, BridgeProgram, ChatFault, ChatProbe, ProbeEvent, ProbeLaunch, ProbeStart,
    ProbeStatus, RebuildTiming,
};

static DAEMONS: Mutex<Vec<Weak<Daemon>>> = Mutex::new(Vec::new());

pub(crate) fn register(daemon: &Arc<Daemon>) {
    let mut daemons = DAEMONS.lock().unwrap_or_else(PoisonError::into_inner);
    daemons.retain(|daemon| daemon.strong_count() > 0);
    daemons.push(Arc::downgrade(daemon));
}

/// The newest daemon on `data`: one that stopped may linger a while after another started.
fn daemon(data: &Path) -> Option<Arc<Daemon>> {
    DAEMONS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .rev()
        .filter_map(Weak::upgrade)
        .find(|daemon| daemon.paths.data_dir() == data)
}

/// The TCP forwarding rules that have a listener (running, or waiting for its account), on the
/// daemon whose data folder is `data`; `None` without such a daemon. Unlike `port.list`, asking
/// makes none.
pub async fn forwarding_listeners(data: &Path) -> Option<Vec<String>> {
    Some(daemon(data)?.ports.listener_rules().await)
}

/// How many sub-sessions Claude opened in `instance` still count toward its task limit, on the
/// daemon whose data folder is `data`.
pub fn sub_sessions(data: &Path, instance: InstanceId) -> Option<usize> {
    Some(daemon(data)?.team.sub_session_count(instance))
}

/// Hands a sign-in's `claude://` link to the open `desktop.open` stream of `instance`, as the
/// watch of the account's browser does, on the daemon whose data folder is `data`; whether that
/// stream took it. `None` without such a daemon.
pub fn hand_desktop_link(data: &Path, instance: InstanceId, link: &str) -> Option<bool> {
    Some(daemon(data)?.desktop.hand_link(instance, link.to_owned()))
}

/// What `instance`'s last `desktop.open` would have put in its Linux and started, on the
/// daemon whose data folder is `data`: `{argv, plugin, chat}`, the launcher's command line,
/// Claude Manager's plugin files by path (`null` without one) and the Chat tab's entries.
/// `None` before any opening, or without such a daemon.
pub fn desktop_launch(data: &Path, instance: InstanceId) -> Option<Value> {
    let handle = daemon(data)?.instances.get(instance)?;
    match handle.account()? {
        crate::runtime::Account::Fake(account) => account.desktop_launch(),
        crate::runtime::Account::Real(_) => None,
    }
}

/// `tools/list` of the built-in `cm-feedback` server.
pub fn claude_feedback_tools() -> Value {
    crate::feedback::claude::definitions()
}

/// Calls the built-in `cm-feedback` tool `name` as `instance`'s Claude would, working in `cwd`,
/// on the daemon whose data folder is `data`; programs the tool runs in Linux run on this
/// computer instead. Answers the `tools/call` result, or `None` without such a daemon.
pub async fn claude_feedback(
    data: &Path,
    instance: InstanceId,
    cwd: &str,
    name: &str,
    arguments: Value,
) -> Option<Value> {
    let daemon = daemon(data)?;
    let session = crate::feedback::claude::Session {
        reports: Arc::clone(&daemon.claude_reports),
        instance,
        cwd: cwd.to_owned(),
        launcher: Arc::new(crate::mcp::host_linux::HostLinux),
    };
    Some(session.call(name.to_owned(), arguments).await)
}

/// `tools/list` of the built-in `cm-pages` server.
pub fn share_pages_tools() -> Value {
    crate::share_pages::definitions()
}

/// Calls the built-in `cm-pages` tool `name` as `instance`'s Claude would, working in `cwd`, on
/// the daemon whose data folder is `data`; the files a page is read from are read on this
/// computer instead of Linux. Answers the `tools/call` result, or `None` without such a daemon.
pub async fn share_pages_tool(
    data: &Path,
    instance: InstanceId,
    cwd: &str,
    name: &str,
    arguments: Value,
) -> Option<Value> {
    let daemon = daemon(data)?;
    let session = crate::share_pages::Session {
        pages: Arc::clone(&daemon.share_pages),
        instance,
        cwd: cwd.to_owned(),
        launcher: Arc::new(crate::mcp::host_linux::HostLinux),
    };
    Some(session.call(name.to_owned(), arguments).await)
}

/// Calls the `team` tool `name` as `leader`'s Claude Code would, working in `cwd` (a path on
/// this computer) in conversation `session`, on the daemon whose data folder is `data`.
/// Answers the `tools/call` result, or `None` without such a daemon.
pub async fn team_tool(
    data: &Path,
    leader: InstanceId,
    cwd: &Path,
    session: Option<&str>,
    name: &str,
    arguments: Value,
) -> Option<Value> {
    let daemon = daemon(data)?;
    Some(
        daemon
            .team
            .call_tool_as(
                leader,
                cwd.to_owned(),
                session.map(str::to_owned),
                name,
                arguments,
            )
            .await,
    )
}

/// Calls the `team` tool `name` as the Claude Code process `pid` (in conversation `session`
/// when it started, as `CLAUDE_CODE_SESSION_ID` says) would through a connection to `server`,
/// one of the ids `cm-mcp connect` names the `team` server by (`builtin:team`, or
/// `builtin:team/desktop` from Claude Manager's plugin for Claude Desktop), working in `cwd`
/// (a path on this computer), on the daemon whose data folder is `data`. Answers the
/// `tools/call` result, or `None` without such a daemon or for another server.
#[allow(clippy::too_many_arguments)]
pub async fn team_tool_through(
    data: &Path,
    leader: InstanceId,
    server: &str,
    cwd: &Path,
    pid: u32,
    session: Option<&str>,
    name: &str,
    arguments: Value,
) -> Option<Value> {
    let daemon = daemon(data)?;
    let caller = crate::mcp::HubCaller {
        pid,
        session: session.map(str::to_ascii_lowercase),
    };
    daemon
        .team
        .call_tool_through(leader, server, cwd.to_owned(), caller, name, arguments)
        .await
}

/// The `team` tools as a connection to `server` lists them; `None` for another server.
pub fn team_tools_through(server: &str) -> Option<Value> {
    crate::team::Team::tool_definitions_through(server)
}

/// Has the simulated `instance` say its Claude Code holds these conversations open, given as
/// the lines Linux's helper prints for `~/.claude/sessions/<pid>.json` (`cmDesktop` marks
/// Claude Desktop's Code tab), on the daemon whose data folder is `data`. Lines that are no
/// registration are dropped, as from Linux. `None` without such a daemon or account.
pub fn open_conversations(data: &Path, instance: InstanceId, lines: &[&str]) -> Option<()> {
    let handle = daemon(data)?.instances.get(instance)?;
    let open = lines
        .iter()
        .filter_map(|line| cm_conversations::registered(line.as_bytes()))
        .collect();
    match handle.account()? {
        crate::runtime::Account::Fake(account) => {
            account.set_open_conversations(open);
            Some(())
        }
        crate::runtime::Account::Real(_) => None,
    }
}

/// Makes the daemon whose data folder is `data` read `open` of `limit` files as this Mac's
/// open files from now on, with `programs` (name, process id, open files) as the programs
/// holding the most, and takes a reading at once as the minute's would. `false` without such a
/// daemon.
pub async fn set_open_files(
    data: &Path,
    open: u64,
    limit: u64,
    programs: &[(&str, u32, u64)],
) -> bool {
    use crate::open_files::source::{Fixed, Holder, Reading};
    let Some(daemon) = daemon(data) else {
        return false;
    };
    let holders = programs
        .iter()
        .map(|(name, pid, open)| Holder {
            name: (*name).to_owned(),
            pid: *pid,
            open: *open,
        })
        .collect();
    daemon.open_files.replace_source(Arc::new(Fixed {
        reading: Reading { open, limit },
        holders,
    }));
    crate::open_files::read(&daemon).await;
    true
}

/// Starts the daemon's own runner of a conversation on chat host `setup.host`, on the daemon
/// whose data folder is `data`, as the chat service will (`chat.start` with `host`).
pub async fn start_chat(
    data: &Path,
    setup: ProbeStart,
) -> Option<Result<ChatProbe, cm_proto::ApiError>> {
    Some(crate::chat::probe::start(daemon(data)?, setup).await)
}

pub use crate::chat::scripted::{ScriptedConversation, ScriptedRunners, ready_and_hello};

/// From now on the daemon whose data folder is `data` starts its conversations on scripted
/// runners (`chat.start`), which a test drives; an ended conversation is kept for `kept` after
/// its last viewer, and the service looks things over every `tick`.
pub fn script_chats(
    data: &Path,
    kept: std::time::Duration,
    tick: std::time::Duration,
) -> Option<ScriptedRunners> {
    let daemon = daemon(data)?;
    let runners = ScriptedRunners::default();
    daemon.chat.use_starter(Arc::new(runners.clone()));
    daemon.chat.set_timing(kept, tick);
    Some(runners)
}

/// From now on `chat.start` on the daemon whose data folder is `data` runs its conversations on
/// the daemon's own runners, as a real one does, with each host's bridge running `bridge(host)`
/// instead of `python3 -I -c …`; an ended conversation is kept for `kept` after its last viewer,
/// and the service looks things over every `tick`.
pub fn run_chats(
    data: &Path,
    bridge: BridgeProgram,
    kept: std::time::Duration,
    tick: std::time::Duration,
) -> Option<()> {
    let daemon = daemon(data)?;
    crate::chat::probe::run_on_own_runners(&daemon, bridge);
    daemon.chat.set_timing(kept, tick);
    Some(())
}

/// From now on conversations started on the daemon whose data folder is `data` are rebuilt as
/// `timing` says when something ends under them.
pub fn rebuild_chats_within(data: &Path, timing: RebuildTiming) -> Option<()> {
    daemon(data)?.chat.set_recovery(timing.policy());
    Some(())
}

/// Makes the runner of the live conversation `chat` fail as `fault` says.
pub async fn break_chat(
    data: &Path,
    chat: &cm_proto::chat::ChatRef,
    fault: ChatFault,
) -> Option<Result<(), cm_proto::ApiError>> {
    let daemon = daemon(data)?;
    let live = match daemon.chat.live(chat) {
        Ok(live) => live,
        Err(error) => return Some(Err(error)),
    };
    live.runner.fault(fault).await;
    Some(Ok(()))
}

/// Makes the live conversation `chat` let go of its whole texts, as the service does with a
/// large one nobody watches; the bytes it freed, none once it is not live.
pub async fn let_go_of_texts(data: &Path, chat: &cm_proto::chat::ChatRef) -> Option<Option<usize>> {
    let live = daemon(data)?.chat.live(chat).ok();
    let Some(live) = live else {
        return Some(None);
    };
    Some(live.runner.drop_full_texts().await.ok())
}

/// Where the live conversation `chat` stands now, as this computer's remote control reads it.
pub async fn chat_now(
    data: &Path,
    chat: &cm_proto::chat::ChatRef,
) -> Option<Result<ChatNow, cm_proto::ApiError>> {
    Some(daemon(data)?.chat.current(chat).await)
}

/// Someone uses the keyboard or mouse of the computer the daemon whose data folder is `data`
/// runs on, just now (`true`), or nobody has (`false`), as the simulated runtime counts it for
/// notifications.
pub fn touch_the_computer(data: &Path, is_touched: bool) -> Option<()> {
    daemon(data)?
        .desk_input
        .simulate(is_touched.then(std::time::Instant::now));
    Some(())
}

/// `instance`'s usage as one of its conversations would report it (Claude Code's window, the
/// share used from 0 to 100, when it resets), on the daemon whose data folder is `data`: the
/// phones' overview, the scheduler and the usage notifications hear of it as of any other.
pub async fn report_usage(
    data: &Path,
    instance: InstanceId,
    limits: &[(&str, f64, Option<&str>)],
) -> Option<()> {
    let daemon = daemon(data)?;
    let limits: Vec<(String, f64, Option<String>)> = limits
        .iter()
        .map(|(kind, percent, resets)| ((*kind).to_owned(), *percent, resets.map(str::to_owned)))
        .collect();
    crate::remote::accounts::fake::report(&daemon, instance, &limits).await;
    Some(())
}

/// Who `instance`'s Linux is signed in as for the phones' overview, in place of what the
/// simulated runtime says (`Some(None)`: signed out); `None` gives the runtime's back.
pub fn sign_in_as(data: &Path, instance: InstanceId, email: Option<Option<&str>>) -> Option<()> {
    let daemon = daemon(data)?;
    daemon
        .remote_accounts
        .fake
        .sign_in(instance, email.map(|email| email.map(str::to_owned)));
    daemon.remote_accounts.stir();
    Some(())
}

/// `instance`'s Claude Code asks to sign in, as when it opens Claude's sign-in page in a
/// session of its own, on the daemon whose data folder is `data`: whether that became a pending
/// request (`login.requested`), which ends as any other does.
pub fn ask_to_sign_in(data: &Path, instance: InstanceId) -> Option<bool> {
    let daemon = daemon(data)?;
    let page = url::Url::parse("https://claude.ai/oauth/authorize?code=true&state=test").ok()?;
    Some(
        daemon
            .logins
            .opened(instance, cm_model::SessionId::generate(), &page),
    )
}

/// The person's choice of chat engine on the daemon whose data folder is `data`, as the
/// settings would set it (not saved).
pub fn prefer_chat_engine(data: &Path, preference: cm_model::ChatEnginePreference) -> Option<()> {
    let daemon = daemon(data)?;
    daemon
        .preferences
        .send_modify(|preferences| preferences.chat_engine = preference);
    Some(())
}

/// A window place watching a conversation in-process, as `chat.watch` would, without reading
/// what it is pushed until asked: for what a slow viewer gets.
pub struct ChatWatchProbe(crate::chat::Watch);

impl ChatWatchProbe {
    /// What it was given on opening, as the stream's first frame.
    pub fn opened(&self) -> Value {
        serde_json::to_value(cm_proto::ChatWatchEvent::Opened(self.0.opened.clone()))
            .unwrap_or_default()
    }

    /// The next push as the stream's frame; `None` once the viewer was let go.
    pub async fn next(&mut self) -> Option<Value> {
        let push = self.0.next().await?;
        let frame = crate::chat::stream::frame(push);
        Some(serde_json::to_value(frame).unwrap_or_default())
    }
}

/// Opens `chat` as window `window`'s tab on the daemon whose data folder is `data`.
pub async fn watch_chat(
    data: &Path,
    window: &str,
    chat: cm_proto::chat::ChatRef,
) -> Option<Result<ChatWatchProbe, cm_proto::ApiError>> {
    let viewer = crate::chat::Viewer::window(
        window,
        cm_proto::ViewerPlace::Tab,
        1,
        crate::chat::handlers::offered(cm_proto::ClientKind::Gui),
    );
    watch_chat_as(data, viewer, chat).await
}

/// Opens `chat` as a paired phone `phone` would, given the shared capabilities only.
pub async fn watch_chat_as_phone(
    data: &Path,
    phone: &str,
    chat: cm_proto::chat::ChatRef,
) -> Option<Result<ChatWatchProbe, cm_proto::ApiError>> {
    let viewer = crate::chat::Viewer::phone(phone, None, cm_proto::chat::Capability::V1.to_vec());
    watch_chat_as(data, viewer, chat).await
}

async fn watch_chat_as(
    data: &Path,
    viewer: crate::chat::Viewer,
    chat: cm_proto::chat::ChatRef,
) -> Option<Result<ChatWatchProbe, cm_proto::ApiError>> {
    let daemon = daemon(data)?;
    let opened = daemon.chat.open(
        viewer,
        cm_proto::chat::OpenChat {
            chat,
            epoch: None,
            after: None,
        },
    );
    Some(opened.await.map(ChatWatchProbe))
}

/// From now on the teams' goals on the daemon whose data folder is `data` go idle after
/// `idle` without a turn while nobody watches, and are looked over every `tick`.
pub fn time_leads(data: &Path, idle: std::time::Duration, tick: std::time::Duration) -> Option<()> {
    daemon(data)?.leads.set_timing(crate::lead::Timing {
        idle,
        tick,
        ready: crate::lead::READY,
        menu: crate::lead::MENU,
    });
    Some(())
}

/// From now on a menu of Claude Code's own that holds a goal's terminal is told of (the
/// goal's `menuSince`) once it has for `menu`, on the daemon whose data folder is `data`.
pub fn time_lead_menus(data: &Path, menu: std::time::Duration) -> Option<()> {
    let leads = &daemon(data)?.leads;
    leads.set_timing(crate::lead::Timing {
        menu,
        ..leads.timing()
    });
    Some(())
}

/// Whether the daemon whose data folder is `data` lets `instance`'s Linux connect to the lead
/// `team` server `server` from a Claude Code that started with `session`, and for which goal.
pub fn admits_lead_server(
    data: &Path,
    instance: InstanceId,
    server: &str,
    session: Option<&str>,
) -> Option<Result<String, String>> {
    let daemon = daemon(data)?;
    Some(
        daemon
            .team
            .admits_lead_server(instance, server, session)
            .map(|admission| admission.caller.goal),
    )
}

/// Hands the teams' goals on the daemon whose data folder is `data` a task's news, in place of
/// the notifications of tasks the scheduler ran (`docs/role-teams.md`〈通知〉).
pub fn give_lead_news(data: &Path, note: cm_proto::TeamNotification) -> Option<()> {
    let daemon = daemon(data)?;
    daemon.leads.give_news(&daemon, note);
    Some(())
}

/// The news handed with [`give_lead_news`] that no goal's conversation took yet.
pub fn lead_news_left(data: &Path) -> Option<Vec<cm_proto::TeamNotification>> {
    Some(daemon(data)?.leads.news_left())
}

/// The daemon whose data folder is `data` hears the server say `disabled`, as the update
/// check's `disabledFeatures` does (`{"chatEngine": {"reason": …}}` turns the daemon's chat
/// engine off; `None` or `{}` allows it again). Whether that changed anything.
pub fn hear_disabled_features(data: &Path, disabled: Option<Value>) -> Option<bool> {
    let daemon = daemon(data)?;
    let disabled = disabled.unwrap_or_else(|| serde_json::json!({}));
    Some(
        daemon
            .chat
            .surroundings
            .switch
            .heard(Some(&disabled))
            .is_some(),
    )
}

/// A connection to a 監工 conversation's `team` server (`builtin:team/lead/<team>`), as
/// `instance`'s Claude Code that started with `session` would have through its hub, on the
/// daemon whose data folder is `data`: admitted as the hub admits it. Why it was refused
/// otherwise.
pub async fn open_lead_tools(
    data: &Path,
    instance: InstanceId,
    server: &str,
    session: Option<&str>,
) -> Option<Result<LeadConnection, String>> {
    use crate::mcp::{GuestPipe, ToGuest};
    let daemon = daemon(data)?;
    let admission = match daemon.team.admits_lead_server(instance, server, session) {
        Ok(admission) => admission,
        Err(refused) => return Some(Err(refused)),
    };
    let (to_tools, output) = tokio::sync::mpsc::channel::<bytes::Bytes>(16);
    let (input, from_tools) = tokio::sync::mpsc::channel::<ToGuest>(16);
    let cancel = tokio_util::sync::CancellationToken::new();
    tokio::spawn(crate::team::serve_lead(
        Arc::clone(&daemon.team),
        instance,
        admission,
        GuestPipe { input, output },
        cancel.clone(),
    ));
    let mut connection = LeadConnection {
        to_tools,
        from_tools,
        pending: Vec::new(),
        next: 1,
        cancel,
    };
    let initialize = serde_json::json!({"protocolVersion": "2025-06-18", "capabilities": {},
        "clientInfo": {"name": "test", "version": "1"}});
    if let Err(error) = connection.ask("initialize", initialize).await {
        return Some(Err(error));
    }
    let initialized = serde_json::json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
    if connection.send(&initialized).await.is_err() {
        return Some(Err("the lead tools closed".into()));
    }
    Some(Ok(connection))
}

/// See [`open_lead_tools`].
pub struct LeadConnection {
    to_tools: tokio::sync::mpsc::Sender<bytes::Bytes>,
    from_tools: tokio::sync::mpsc::Receiver<crate::mcp::ToGuest>,
    pending: Vec<u8>,
    next: u64,
    cancel: tokio_util::sync::CancellationToken,
}

impl LeadConnection {
    async fn send(&self, line: &Value) -> Result<(), ()> {
        self.to_tools
            .send(bytes::Bytes::from(format!("{line}\n")))
            .await
            .map_err(|_| ())
    }

    /// The `result` of request `method`, or that the connection closed.
    async fn ask(&mut self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next;
        self.next += 1;
        let request =
            serde_json::json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
        let closed = || "the lead tools closed".to_owned();
        self.send(&request).await.map_err(|()| closed())?;
        loop {
            while let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.pending.drain(..=end).collect();
                if let Ok(message) = serde_json::from_slice::<Value>(&line)
                    && message["id"] == id
                {
                    return Ok(message["result"].clone());
                }
            }
            match self.from_tools.recv().await {
                Some(crate::mcp::ToGuest::Data(bytes)) => self.pending.extend_from_slice(&bytes),
                Some(crate::mcp::ToGuest::Eof) | None => return Err(closed()),
            }
        }
    }

    /// The `tools/call` result of tool `name`, or that the connection closed.
    pub async fn call(&mut self, name: &str, arguments: Value) -> Result<Value, String> {
        self.ask(
            "tools/call",
            serde_json::json!({"name": name, "arguments": arguments}),
        )
        .await
    }
}

impl Drop for LeadConnection {
    fn drop(&mut self) {
        self.cancel.cancel();
    }
}

/// Calls the lead `team` tool `name` once over a connection [`open_lead_tools`] opens. The
/// `tools/call` result, or why the connection was refused.
pub async fn lead_tool(
    data: &Path,
    instance: InstanceId,
    server: &str,
    session: Option<&str>,
    name: &str,
    arguments: Value,
) -> Option<Result<Value, String>> {
    let mut connection = match open_lead_tools(data, instance, server, session).await? {
        Ok(connection) => connection,
        Err(refused) => return Some(Err(refused)),
    };
    Some(connection.call(name, arguments).await)
}

/// Lets the daemon whose data folder is `data` hand out new work the old way (an account's own
/// 協作), for tests of the runs it shares with teams; the app never can.
pub fn allow_old_collaboration(data: &Path) -> Option<()> {
    daemon(data)?.team.allow_old_work();
    Some(())
}

/// Queues task `job`'s accepted work in its goal's integration branch, as part B2's accept does
/// after each acceptance (`docs/team-dispatch.md`〈佇列〉), on the daemon whose data folder is
/// `data`; the merge queue goes on by itself.
pub async fn queue_merge(data: &Path, job: &str) -> Option<()> {
    daemon(data)?.team.queue_merge(job).await;
    Some(())
}
