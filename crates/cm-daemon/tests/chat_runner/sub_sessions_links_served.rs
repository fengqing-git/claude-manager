//! Who is whose sub-session goes by the account's links (`conversations.link`), as its lists show
//! them: whatever a start says of it, whichever of the two is opened first, and from the moment
//! the links change. What Claude is told of its sub-sessions, what it may ask of them, who hears
//! of their turns and what the account's task limit counts all go by the same.

use std::cell::Cell;
use std::time::Duration;

use cm_daemon::testing::{link_started, start_for_plugin};
use cm_daemon::{Endpoints, Options, RuntimeChoice};
use cm_model::{InstanceId, Provider};
use cm_proto::chat::{ChatListQuery, ChatRef, ConversationState};
use cm_proto::{
    ApiError, ChatRecord, ClientHello, ClientKind, ErrorCode, FillInLinks, Frame, FrameCodec,
    Hello, InstancePatch, KeptLink, LinkConversation, NewChatHost, PROTOCOL_VERSION, Request,
    Response, UpdateInstance, method,
};
use futures::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::net::UnixStream;
use tokio_util::codec::Framed;

use crate::common::{TestDaemon, canonical, fast_timing, ready_instance, share, test_shortcuts};
use crate::served::{Served, eventually};
use crate::sub_sessions_switch_served::{
    OPUS, SWITCH_ALL, offer_models, turn_end, turn_start, user, words,
};
use crate::support::{NEXT, Run, contains, event, file_until, parse_lines};

const LEAD: &str = "0a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const OTHER: &str = "0b4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const CHILD: &str = "0c4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const SECOND: &str = "0d4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

/// Long enough for what waits to have gone in, were it to.
const A_WHILE: Duration = Duration::from_secs(2);
/// The last release whose windows kept links of their own over the account's.
const OLDER_WINDOW: &str = "0.1.73";

/// A conversation that is open.
struct Open {
    host: String,
    chat: ChatRef,
}

/// An account whose saved conversations are opened from its list.
struct Account {
    served: Served,
    /// How many Claude Codes ran so far.
    runs: u32,
    asked: Cell<u32>,
}

impl Account {
    async fn start() -> Self {
        Self::on(Served::start().await).await
    }

    async fn on(served: Served) -> Self {
        offer_models(&served).await;
        Self {
            served,
            runs: 0,
            asked: Cell::new(0),
        }
    }

    /// Two accounts, "Work" and "Home", share the project's folder, and both list the saved
    /// conversations of it.
    async fn beside_another() -> Self {
        let dir = TempDir::new().unwrap();
        let shortcuts = test_shortcuts(dir.path(), "/bin/zsh");
        let home = shortcuts.home.clone();
        let daemon = TestDaemon::launch_with(dir, move |paths, secrets, open_app| Options {
            paths: paths.clone(),
            runtime: RuntimeChoice::Fake,
            secrets,
            home,
            timing: fast_timing(),
            shortcuts,
            endpoints: Endpoints::unchecked(),
            open_app,
        });
        let run = Run::in_daemon(daemon.await).await;
        let folder = canonical(run.project.path());
        let folder = folder.to_str().unwrap();
        let records = run.daemon.home().join(".claude/projects");
        let records = records.join(cm_conversations::project_key(folder));
        std::fs::create_dir_all(&records).unwrap();
        for session in [LEAD, OTHER, CHILD, SECOND] {
            let said = json!({"type": "user", "cwd": folder, "timestamp": "2026-11-17T08:00:00.000Z",
                "message": {"role": "user", "content": "Go on"}});
            std::fs::write(
                records.join(format!("{session}.jsonl")),
                format!("{said}\n"),
            )
            .unwrap();
        }
        ready_instance(&run.client, "Home").await;
        for account in run.client.call::<method::InstanceList>(()).await.unwrap() {
            let id = account.instance.id;
            share(&run.client, run.project.path(), id).await;
            let patch = InstancePatch {
                sync_host_sessions: Some(true),
                ..InstancePatch::default()
            };
            let synced = UpdateInstance { id, patch };
            let synced = run.client.call::<method::InstanceUpdate>(synced);
            synced.await.unwrap();
        }
        Self::on(Served::serve(run).await).await
    }

    async fn stop(self) {
        self.served.stop().await;
    }

    /// The daemon and every window start anew, and nothing is open.
    async fn restart(self) -> Self {
        let served = self.served.restart().await;
        Self { served, ..self }
    }

    async fn open(&mut self, session: &str) -> Open {
        self.open_saying(session, json!({})).await
    }

    /// Opened by a start that says more of it.
    async fn open_saying(&mut self, session: &str, said: Value) -> Open {
        let mut start = json!({"resume": {"session": session, "isFork": false}});
        if let (Some(start), Some(said)) = (start.as_object_mut(), said.as_object()) {
            start.extend(said.clone());
        }
        let (host, started) = self.served.start_chat(start).await;
        self.is_up(host, started.chat, session).await
    }

    /// Opened from the list of `account`, whichever that is.
    async fn open_in(&mut self, account: &str, session: &str) -> Open {
        let host = NewChatHost {
            instance: account.into(),
            cwd: self.served.run.project.path().to_str().unwrap().into(),
            record: ChatRecord(json!({"v": 2})),
            provider: None,
        };
        let host = self.served.app.call::<method::ChatHostCreate>(host);
        let host = host.await.unwrap().id;
        let start = json!({"resume": {"session": session, "isFork": false}});
        let started = self.served.start_in(&host, start).await.unwrap();
        self.is_up(host, started.chat, session).await
    }

    /// The Claude of `parent` starts one in the turn it is at, which the person's words began.
    async fn starts(&mut self, parent: &Open) -> Open {
        let input = json!({"title": "Docs", "prompt": "Check the docs", "context": "",
            "worktree": false, "folder": null, "isAsked": true});
        let id = self.asks(parent, "session", "start_session", input);
        let answer = self.answered(parent, &id).await;
        assert_eq!(answer["decision"], "allow", "{answer}");
        let session = answer["answers"]["id"].as_str().unwrap();
        let hosts = self.served.run.hosts().await.into_iter();
        let mut chats = hosts.filter_map(|host| Some((host.id, host.chat?)));
        let (host, chat) = chats.find(|(_, chat)| chat.session == session).unwrap();
        self.is_up(host, chat, session).await
    }

    async fn is_up(&mut self, host: String, chat: ChatRef, session: &str) -> Open {
        self.runs += 1;
        self.served.hello(&host, self.runs, session).await;
        Open { host, chat }
    }

    async fn link(&self, session: &str, parent: Option<&str>) {
        self.try_link(session, parent).await.unwrap();
    }

    async fn try_link(&self, session: &str, parent: Option<&str>) -> Result<(), ApiError> {
        self.link_in("Work", session, parent).await
    }

    async fn link_in(
        &self,
        account: &str,
        session: &str,
        parent: Option<&str>,
    ) -> Result<(), ApiError> {
        let link = LinkConversation {
            instance: account.into(),
            session: session.into(),
            parent: parent.map(str::to_owned),
            title: None,
        };
        let app = &self.served.app;
        app.call::<method::ConversationsLink>(link).await
    }

    /// A window of this release offers what an earlier one had kept to itself.
    async fn window_remembers(&self, session: &str, parent: &str) {
        let kept = FillInLinks {
            instance: "Work".into(),
            links: vec![KeptLink {
                session: session.into(),
                parent: parent.into(),
                title: None,
            }],
        };
        let app = &self.served.app;
        app.call::<method::ConversationsFillInLinks>(kept)
            .await
            .unwrap();
    }

    /// A window of the last release that kept links of its own says what it remembers.
    async fn older_window_links(&self, session: &str, parent: &str) {
        let socket = self.served.run.daemon.paths.socket();
        let stream = UnixStream::connect(socket).await.unwrap();
        let mut window = Framed::new(stream, FrameCodec::new());
        let hello = ClientHello::Hello(Hello {
            protocol: PROTOCOL_VERSION,
            client: ClientKind::Gui,
            version: OLDER_WINDOW.to_owned(),
            knows_providers: vec![Provider::Claude, Provider::Codex],
        });
        let link = Request {
            id: 1,
            method: "conversations.link".to_owned(),
            params: json!({"instance": "Work", "session": session, "parent": parent,
                "title": "As it was"}),
        };
        window.send(Frame::control(&hello).unwrap()).await.unwrap();
        window.next().await.unwrap().unwrap();
        window.send(Frame::control(&link).unwrap()).await.unwrap();
        let answer = window.next().await.unwrap().unwrap();
        let answer = answer.decode_control::<Response>().unwrap().unwrap();
        answer.into_result().unwrap();
    }

    /// Whose sub-session the list of open conversations says that `session` is.
    async fn parent_of(&self, session: &str) -> Option<String> {
        let app = &self.served.app;
        let query = ChatListQuery::default();
        let live = app.call::<method::ChatList>(query).await.unwrap().live;
        let entry = live.into_iter().find(|entry| entry.chat.session == session);
        entry.expect("it is open").parent
    }

    async fn instance(&self) -> InstanceId {
        self.served.run.hosts().await[0].instance
    }

    /// How many sub-sessions the account's task limit counts.
    async fn counted(&self) -> usize {
        let data = self.served.run.daemon.paths.data_dir();
        cm_daemon::testing::sub_sessions(data, self.instance().await).unwrap()
    }

    fn says(&self, chat: &Open, events: impl IntoIterator<Item = Value>) {
        let lines: Vec<Value> = events.into_iter().map(event).collect();
        self.served.run.say(&chat.host, &lines);
    }

    fn sent(&self, chat: &Open, kind: &str) -> Vec<Value> {
        let file = self.served.run.bridge(&chat.host).join("commands.jsonl");
        let mut commands = parse_lines(&std::fs::read(file).unwrap_or_default());
        commands.retain(|command| command["type"] == kind);
        commands
    }

    /// What was put into the box of `chat` and sent.
    fn given(&self, chat: &Open) -> Vec<String> {
        // Not the looks at what the box holds.
        let mut fills = self.sent(chat, "fill_prompt");
        fills.retain(|fill| fill["over"].is_null());
        let text = |fill: &Value| fill["text"].as_str().unwrap().to_owned();
        fills.iter().map(text).collect()
    }

    fn times_given(&self, chat: &Open, words: &str) -> usize {
        let given = self.given(chat);
        given.iter().map(|text| text.matches(words).count()).sum()
    }

    /// `words` go into `chat`, which begins its turn `turn` with them.
    async fn takes_up(&self, chat: &Open, words: &str, turn: &str) {
        eventually(|| async { self.times_given(chat, words) > 0 }).await;
        let given = self.given(chat);
        let text = given.iter().rfind(|text| text.contains(words)).unwrap();
        self.says(chat, [turn_start(turn), user(text, "composer")]);
    }

    /// `chat` is at work in its turn `turn`, which the person began.
    async fn works(&self, chat: &Open, turn: &str) {
        self.says(chat, [turn_start(turn), user("Go on", "composer")]);
        let data = self.served.run.daemon.paths.data_dir();
        eventually(|| async {
            let now = cm_daemon::testing::chat_now(data, &chat.chat).await;
            matches!(now, Some(Ok(now)) if now.status.state != ConversationState::Idle)
        })
        .await;
    }

    fn ends(&self, chat: &Open, turn: &str, reply: &str) {
        self.says(chat, [words(turn, reply), turn_end(turn)]);
    }

    /// The Claude of `chat` uses one of the app's tools: the request's id.
    fn asks(&self, chat: &Open, kind: &str, tool: &str, input: Value) -> String {
        let id = format!("r-{}", self.asked.replace(self.asked.get() + 1));
        let line = json!({"type": "permission", "id": id, "kind": kind,
            "tool": format!("mcp__cm__{tool}"), "input": input});
        self.served.run.say(&chat.host, &[line]);
        id
    }

    async fn answered(&self, chat: &Open, id: &str) -> Value {
        let found = || {
            let mut answers = self.sent(chat, "answer").into_iter();
            answers.find(|answer| answer["id"] == id)
        };
        eventually(|| async { found().is_some() }).await;
        found().unwrap()
    }

    /// The ids `list_sessions` gives the Claude of `chat`.
    async fn listed(&self, chat: &Open) -> Vec<String> {
        let id = self.asks(chat, "sessions", "list_sessions", json!({}));
        let answer = self.answered(chat, &id).await;
        let rows = answer["answers"]["sessions"].as_array().unwrap().iter();
        rows.map(|row| row["id"].as_str().unwrap().to_owned())
            .collect()
    }

    /// The Claude of `chat` sends `message` to `session`: whether it may.
    async fn tells(&self, chat: &Open, session: &str, message: &str) -> bool {
        let input = json!({"session": session, "message": message});
        let id = self.asks(chat, "session_message", "send_to_session", input);
        self.answered(chat, &id).await["decision"] == "allow"
    }

    /// `chat` was started as a sub-session of `parent`.
    async fn is_kept_under(&self, chat: &Open, parent: &str) {
        let kept = self.served.run.daemon.paths.data_dir().join("chats");
        let kept = kept.join(&chat.host).join("conversation.json");
        let under = format!("\"parent\":\"{parent}\"");
        file_until(&kept, |bytes| contains(bytes, under.as_bytes())).await;
    }

    /// `reply` waits until `session` can be told of it.
    async fn waits_for(&self, session: &str, reply: &str) {
        let kept = self.served.run.daemon.paths.data_dir().join("sub_sessions");
        file_until(&kept.join(format!("{session}.json")), |bytes| {
            String::from_utf8_lossy(bytes).contains(reply)
        })
        .await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_put_under_another_in_the_list_is_its_sub_session_whichever_opens_first() {
    for order in [[CHILD, LEAD], [LEAD, CHILD]] {
        let mut account = Account::start().await;
        account.link(CHILD, Some(LEAD)).await;
        let first = account.open(order[0]).await;
        let second = account.open(order[1]).await;
        let (child, lead) = match order[0] {
            CHILD => (first, second),
            _ => (second, first),
        };
        assert_eq!(account.listed(&lead).await, [CHILD]);
        assert!(account.listed(&child).await.is_empty());
        assert_eq!(account.parent_of(CHILD).await.as_deref(), Some(LEAD));
        assert_eq!(account.counted().await, 1);

        // It goes on with another model,
        account.says(&lead, [turn_start("p1"), user(SWITCH_ALL, "composer")]);
        let to_opus = json!({"model": "opus", "isAsked": true});
        let switch = account.asks(&lead, "session_model", "set_session_model", to_opus);
        eventually(|| async { !account.sent(&child, "switch_model").is_empty() }).await;
        let asked = &account.sent(&child, "switch_model")[0]["requestId"];
        let model = json!({"kind": "model", "requestId": asked, "model": OPUS,
            "text": "Set model to Opus 5.6"});
        account.says(&child, [model]);
        let switched = account.answered(&lead, &switch).await;
        assert_eq!(switched["decision"], "allow", "{switched}");
        assert_eq!(switched["answers"]["sessions"][0]["id"], CHILD);

        // is told something, and what it says of it is heard.
        assert!(account.tells(&lead, CHILD, "Also check the docs").await);
        account.says(&lead, [turn_end("p1")]);
        account.takes_up(&child, "Also check the docs", "t1").await;
        account.ends(&child, "t1", "The docs are fine.");
        account.takes_up(&lead, "> The docs are fine.", "p2").await;
        account.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn put_under_another_it_is_that_ones_at_once_and_stays_so() {
    let mut account = Account::start().await;
    account.link(CHILD, Some(LEAD)).await;
    let lead = account.open(LEAD).await;
    let child = account.open(CHILD).await;
    let other = account.open(OTHER).await;
    assert_eq!(account.listed(&lead).await, [CHILD]);

    account.link(CHILD, Some(OTHER)).await;
    assert!(account.listed(&lead).await.is_empty());
    assert_eq!(account.listed(&other).await, [CHILD]);
    assert!(!account.tells(&lead, CHILD, "Stop there").await);
    assert!(account.tells(&other, CHILD, "Check the docs").await);
    account.takes_up(&child, "Check the docs", "t1").await;
    assert_eq!(account.times_given(&child, "Stop there"), 0);
    eventually(|| async { account.parent_of(CHILD).await.as_deref() == Some(OTHER) }).await;

    // A window of the release before says where it remembers it, as it does each time it opens.
    account.older_window_links(CHILD, LEAD).await;
    assert!(account.listed(&lead).await.is_empty());
    assert_eq!(account.listed(&other).await, [CHILD]);

    // Everything is opened anew, the conversation by a window that says so too.
    let mut account = account.restart().await;
    account.open_saying(CHILD, json!({"parent": LEAD})).await;
    account.older_window_links(CHILD, LEAD).await;
    let lead = account.open(LEAD).await;
    let other = account.open(OTHER).await;
    assert!(account.listed(&lead).await.is_empty());
    assert_eq!(account.listed(&other).await, [CHILD]);
    account.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn taken_out_it_is_nobodys_and_no_memory_puts_it_back() {
    let mut account = Account::start().await;
    account.link(CHILD, Some(LEAD)).await;
    let lead = account.open(LEAD).await;
    let child = account.open(CHILD).await;
    account.works(&child, "t1").await;
    assert_eq!(account.counted().await, 1);

    account.link(CHILD, None).await;
    assert!(account.listed(&lead).await.is_empty());
    assert!(!account.tells(&lead, CHILD, "Stop there").await);
    assert_eq!(account.counted().await, 0);
    account.older_window_links(CHILD, LEAD).await;
    assert!(account.listed(&lead).await.is_empty());
    // What it does is the person's alone to hear of.
    account.ends(&child, "t1", "All green.");
    tokio::time::sleep(A_WHILE).await;
    assert!(account.given(&lead).is_empty());

    let mut account = account.restart().await;
    account.open_saying(CHILD, json!({"parent": LEAD})).await;
    let lead = account.open(LEAD).await;
    assert!(account.listed(&lead).await.is_empty());
    assert_eq!(account.parent_of(CHILD).await, None);
    account.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_the_account_never_heard_is_put_down_from_a_start_and_from_an_older_window() {
    let mut account = Account::start().await;
    account.open(LEAD).await;
    account.open_saying(CHILD, json!({"parent": LEAD})).await;
    eventually(|| async { account.parent_of(CHILD).await.as_deref() == Some(LEAD) }).await;
    account.older_window_links(SECOND, LEAD).await;

    // Whatever its next start says.
    let mut account = account.restart().await;
    let lead = account.open(LEAD).await;
    account.open_saying(CHILD, json!({"parent": OTHER})).await;
    account.open(SECOND).await;
    assert_eq!(account.listed(&lead).await, [CHILD, SECOND]);
    account.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_report_that_waits_goes_to_the_one_it_is_put_under_and_to_no_other() {
    let mut account = Account::start().await;
    account.link(CHILD, Some(LEAD)).await;
    let lead = account.open(LEAD).await;
    let other = account.open(OTHER).await;
    let child = account.open(CHILD).await;
    account.works(&lead, "p1").await;
    account.works(&child, "t1").await;
    account.ends(&child, "t1", "All green.");
    account.waits_for(LEAD, "All green.").await;

    account.link(CHILD, Some(OTHER)).await;
    account.takes_up(&other, "> All green.", "o1").await;
    account.ends(&lead, "p1", "Done.");
    tokio::time::sleep(A_WHILE).await;
    assert!(account.given(&lead).is_empty(), "it went to the other");
    assert_eq!(account.times_given(&other, "All green."), 1);
    account.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_is_reported_to_the_one_it_is_under_as_it_ends() {
    let mut account = Account::start().await;
    account.link(CHILD, Some(LEAD)).await;
    let lead = account.open(LEAD).await;
    let other = account.open(OTHER).await;
    let child = account.open(CHILD).await;
    account.works(&child, "t1").await;
    account.link(CHILD, Some(OTHER)).await;
    account.ends(&child, "t1", "All green.");
    account.takes_up(&other, "> All green.", "o1").await;

    // Under one that is closed, it waits until that is opened.
    account.works(&child, "t2").await;
    account.link(CHILD, Some(SECOND)).await;
    account.ends(&child, "t2", "The docs are fine.");
    account.waits_for(SECOND, "The docs are fine.").await;
    account.ends(&other, "o1", "Good.");
    let second = account.open(SECOND).await;
    account
        .takes_up(&second, "> The docs are fine.", "s1")
        .await;
    tokio::time::sleep(A_WHILE).await;
    assert!(account.given(&lead).is_empty());
    assert_eq!(account.given(&other).len(), 1);
    assert_eq!(account.given(&second).len(), 1);
    account.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_on_its_way_to_it_goes_in_once() {
    let mut account = Account::start().await;
    account.link(CHILD, Some(LEAD)).await;
    let lead = account.open(LEAD).await;
    let other = account.open(OTHER).await;
    let child = account.open(CHILD).await;
    account.works(&child, "t1").await;
    assert!(account.tells(&lead, CHILD, "Check the docs").await);
    account.link(CHILD, Some(OTHER)).await;
    assert!(account.tells(&other, CHILD, "And the tests").await);
    account.ends(&child, "t1", "All green.");
    account.takes_up(&child, "Check the docs", "t2").await;
    account.ends(&child, "t2", "Both are fine.");
    eventually(|| async { account.times_given(&child, "And the tests") == 1 }).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(account.times_given(&child, "Check the docs"), 1);
    assert_eq!(account.times_given(&child, "And the tests"), 1);
    account.stop().await;
}

/// `command` at the terminal makes the Claude Code go on in `session`.
fn goes_on_in(session: &str, command: &str) -> [Value; 2] {
    [
        json!({"kind": "command_output", "name": command, "args": "", "text": ""}),
        json!({"kind": "turn_start", "turn": "n1", "session": session}),
    ]
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clear_takes_the_open_sub_sessions_along_and_leaves_the_others() {
    let mut account = Account::start().await;
    for session in [CHILD, SECOND] {
        account.link(session, Some(LEAD)).await;
    }
    let lead = account.open(LEAD).await;
    account.open(CHILD).await;
    account.says(&lead, goes_on_in(NEXT, "clear"));
    eventually(|| async { account.parent_of(CHILD).await.as_deref() == Some(NEXT) }).await;
    assert_eq!(account.listed(&lead).await, [CHILD]);
    account.says(&lead, [turn_end("n1")]);

    let mut account = account.restart().await;
    let next = account.open(NEXT).await;
    let lead = account.open(LEAD).await;
    account.open(CHILD).await;
    account.open(SECOND).await;
    assert_eq!(account.listed(&next).await, [CHILD]);
    assert_eq!(account.listed(&lead).await, [SECOND]);
    account.stop().await;
}

/// As with `/clear`: somebody is to hear them. The original, opened again beside the branch, does
/// not get them back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_branch_takes_the_open_sub_sessions_along_for_good() {
    let mut account = Account::start().await;
    for session in [CHILD, SECOND] {
        account.link(session, Some(LEAD)).await;
    }
    let branch = account.open(LEAD).await;
    let child = account.open(CHILD).await;
    account.works(&child, "t1").await;
    account.says(&branch, goes_on_in(NEXT, "branch"));
    eventually(|| async { account.parent_of(CHILD).await.as_deref() == Some(NEXT) }).await;
    assert_eq!(account.listed(&branch).await, [CHILD]);
    account.says(&branch, [turn_end("n1")]);
    account.ends(&child, "t1", "All green.");
    account.takes_up(&branch, "> All green.", "n2").await;
    account.says(&branch, [turn_end("n2")]);

    let original = account.open(LEAD).await;
    assert!(account.listed(&original).await.is_empty());
    assert_eq!(account.listed(&branch).await, [CHILD]);
    account.works(&child, "t2").await;
    account.ends(&child, "t2", "The docs are fine.");
    account
        .takes_up(&branch, "> The docs are fine.", "n3")
        .await;
    assert!(account.given(&original).is_empty());
    // What it starts itself is its own.
    account.works(&original, "o1").await;
    let started = account.starts(&original).await.chat.session;
    assert_eq!(account.listed(&original).await, [&*started]);
    assert_eq!(account.listed(&branch).await, [CHILD]);
    account.says(&branch, [turn_end("n3")]);
    account.says(&original, [turn_end("o1")]);

    let mut account = account.restart().await;
    let original = account.open(LEAD).await;
    let branch = account.open(NEXT).await;
    for session in [CHILD, SECOND, &started] {
        account.open(session).await;
    }
    assert_eq!(account.listed(&branch).await, [CHILD]);
    assert_eq!(account.listed(&original).await, [SECOND, &started]);
    account.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_sub_session_that_was_cleared_stays_where_it_is_until_it_is_moved() {
    let mut account = Account::start().await;
    account.link(CHILD, Some(LEAD)).await;
    let lead = account.open(LEAD).await;
    let other = account.open(OTHER).await;
    let child = account.open(CHILD).await;
    account.says(&child, goes_on_in(NEXT, "clear"));
    eventually(|| async {
        let app = &account.served.app;
        let query = ChatListQuery::default();
        let live = app.call::<method::ChatList>(query).await.unwrap().live;
        let mut under = live.iter().filter(|entry| entry.parent.is_some());
        under.any(|entry| entry.chat.session == NEXT && entry.parent.as_deref() == Some(LEAD))
    })
    .await;
    // Claude knows it by the id it was started under.
    assert_eq!(account.listed(&lead).await, [CHILD]);
    account.says(&child, [turn_end("n1")]);
    assert!(account.tells(&lead, CHILD, "Check the docs").await);
    account.takes_up(&child, "Check the docs", "n2").await;

    account.link(NEXT, Some(OTHER)).await;
    assert!(account.listed(&lead).await.is_empty());
    assert_eq!(account.listed(&other).await, [CHILD]);

    let mut account = account.restart().await;
    account.open(NEXT).await;
    let lead = account.open(LEAD).await;
    let other = account.open(OTHER).await;
    assert!(account.listed(&lead).await.is_empty());
    assert_eq!(account.listed(&other).await, [CHILD], "still by that id");
    account.stop().await;
}

/// A copy goes by an id of the app's until Claude Code gives it one, and a window may have kept
/// that one.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_is_found_by_the_id_it_went_by_before_it_had_its_own() {
    let mut account = Account::start().await;
    let lead = account.open(LEAD).await;
    let copied = json!({"resume": {"session": CHILD, "isFork": true}});
    let (host, started) = account.served.start_chat(copied).await;
    let before = started.chat.session.clone();
    account.is_up(host, started.chat, NEXT).await;
    let is_named = || async {
        let hosts = account.served.run.hosts().await;
        let mut chats = hosts.into_iter().filter_map(|host| host.chat);
        chats.any(|chat| chat.session == NEXT)
    };
    eventually(is_named).await;
    account.window_remembers(&before, LEAD).await;
    assert_eq!(account.listed(&lead).await, [NEXT]);
    account.link(&before, None).await;
    assert!(account.listed(&lead).await.is_empty());
    account.link(&before, Some(LEAD)).await;
    assert_eq!(account.listed(&lead).await, [NEXT]);
    account.stop().await;
}

/// The daemon puts a sub-session under the one that started it once it is up, which takes a
/// while: the person may have put it elsewhere by then.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_start_undoes_no_move_that_was_made_meanwhile() {
    let mut account = Account::start().await;
    let lead = account.open(LEAD).await;
    let other = account.open(OTHER).await;
    account.open(CHILD).await;
    account.open(SECOND).await;
    account.link(CHILD, Some(OTHER)).await;
    let data = account.served.run.daemon.paths.data_dir();
    for session in [CHILD, SECOND] {
        let linked = link_started(data, account.instance().await, session, LEAD, "Docs");
        linked.await.unwrap();
    }
    assert_eq!(account.listed(&other).await, [CHILD]);
    assert_eq!(account.listed(&lead).await, [SECOND]);
    account.stop().await;
}

/// Two accounts share the folder and only "Work" was told: opened in "Home" the two are what they
/// are in "Work", and stay in step with it until "Home" is told itself.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn opened_in_another_account_with_the_same_folder_it_is_still_its_sub_session() {
    let mut account = Account::beside_another().await;
    account.link(CHILD, Some(LEAD)).await;
    let child = account.open_in("Home", CHILD).await;
    account.is_kept_under(&child, LEAD).await;
    let lead = account.open_in("Home", LEAD).await;
    let other = account.open_in("Home", OTHER).await;
    assert_eq!(account.listed(&lead).await, [CHILD]);
    assert!(account.tells(&lead, CHILD, "Check the docs").await);
    account.takes_up(&child, "Check the docs", "t1").await;
    account.ends(&child, "t1", "The docs are fine.");
    account.takes_up(&lead, "> The docs are fine.", "p1").await;

    account.link(CHILD, Some(OTHER)).await;
    eventually(|| async { account.parent_of(CHILD).await.as_deref() == Some(OTHER) }).await;
    assert!(account.listed(&lead).await.is_empty());
    assert_eq!(account.listed(&other).await, [CHILD]);
    account.link_in("Home", CHILD, Some(LEAD)).await.unwrap();
    account.link(CHILD, None).await;
    tokio::time::sleep(A_WHILE).await;
    assert_eq!(account.listed(&lead).await, [CHILD]);
    account.stop().await;
}

/// What the two accounts were told puts the one under the other in both, and yet neither reaches
/// into the other account.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_conversation_has_no_say_over_one_that_runs_in_another_account() {
    let mut account = Account::beside_another().await;
    account.link(CHILD, Some(LEAD)).await;
    let lead = account.open_in("Work", LEAD).await;
    let child = account.open_in("Home", CHILD).await;
    eventually(|| async { account.parent_of(CHILD).await.as_deref() == Some(LEAD) }).await;
    assert!(account.listed(&lead).await.is_empty());
    assert!(!account.tells(&lead, CHILD, "Stop there").await);
    let to_opus = json!({"model": "opus", "isAsked": true, "sessions": [CHILD]});
    account.says(&lead, [turn_start("p1"), user(SWITCH_ALL, "composer")]);
    let switch = account.asks(&lead, "session_model", "set_session_model", to_opus);
    let switched = account.answered(&lead, &switch).await;
    let said = &switched["answers"]["sessions"][0]["said"];
    assert_eq!(said, "not open", "{switched}");
    account.says(&lead, [turn_end("p1")]);

    account.works(&child, "t1").await;
    account.ends(&child, "t1", "All green.");
    tokio::time::sleep(A_WHILE).await;
    assert!(account.given(&lead).is_empty());
    assert!(account.given(&child).is_empty());
    assert!(account.sent(&child, "switch_model").is_empty());
    account.stop().await;
}

/// The plugin reads what is said in it, and what it says goes in there.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_a_plugin_opened_is_nobodys_sub_session_and_has_none() {
    let mut account = Account::start().await;
    let lead = account.open(LEAD).await;
    account.open(CHILD).await;
    let data = account.served.run.daemon.paths.data_dir();
    let folder = canonical(account.served.run.project.path());
    let folder = folder.to_str().unwrap();
    let started = start_for_plugin(data, account.instance().await, folder).await;
    let plugins = started.unwrap().unwrap().chat.session;

    for (session, parent) in [(CHILD, plugins.as_str()), (&plugins, LEAD)] {
        let refused = account.try_link(session, Some(parent)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::InvalidRequest);
        assert_eq!(refused.param("reason"), Some("plugin_conversation"));
    }
    // Nor by what a window remembers.
    account.older_window_links(SECOND, &plugins).await;
    account.open(SECOND).await;
    for session in [CHILD, SECOND, plugins.as_str()] {
        assert_eq!(account.parent_of(session).await, None);
    }
    assert!(account.listed(&lead).await.is_empty());
    assert_eq!(account.counted().await, 0);
    account.link(CHILD, Some(LEAD)).await;
    assert_eq!(account.listed(&lead).await, [CHILD]);
    account.stop().await;
}
