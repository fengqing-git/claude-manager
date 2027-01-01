//! For the tests of a conversation that goes on in a copy for another account: an account whose
//! conversations have records on this computer, among them the desk, which another account
//! started, and its sub-sessions. Opened, Claude Code asks whose it is; the person has it copied
//! at the terminal, and Linux then says which copy (`find.py`, whose answers the test plays).
//! The words Claude Code says and the rows it writes are as recorded of 2.1.358.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::time::Duration;

use cm_client::Client;
use cm_daemon::testing::{ChatNow, answer_late_in_linux};
use cm_model::InstanceId;
use cm_proto::chat::ChatRef;
use cm_proto::chat::desktop::ChatDesktop;
use cm_proto::{
    ChatHostState, ChatHostTarget, ChatRecord, ConversationIndex, ConversationLabel,
    DeleteConversation, DeleteInstance, ErrorCode, IndexedConversation, InstancePatch,
    InstanceTarget, LinkConversation, NewChatHost, UpdateInstance, method,
};
use cm_store::Store;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::account_switch::{PROMPT, recorded_question};
use crate::common::codex::at_home_in;
use crate::common::{canonical, ready_instance, share};
use crate::served::{Served, eventually};
use crate::support::{Run, event, file_until, hello, parse_lines};

/// The account whose desk it is, and others the person goes on with it in.
pub const WORK: &str = "Work";
pub const HOME: &str = "Home";
pub const TRAVEL: &str = "Travel";

/// The conversation another account started, and the copies it goes on in, each for the next one.
pub const DESK: &str = "0a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
pub const COPY: &str = "0b4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
pub const LATER_COPY: &str = "0c4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// Its sub-sessions: one that is open meanwhile, and one that is not.
pub const OPEN: &str = "0d4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
pub const CLOSED: &str = "0e4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
/// The copy the open one goes on in, where that is another account's too.
pub const OPEN_COPY: &str = "0fae2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

pub const FIRST_WORDS: &str = "Plan the release";
/// Those of the sub-session that is open.
pub const OPEN_WORDS: &str = "Fix CI";
/// What Claude Code calls a copy, whatever the conversation is called.
pub const MADE_TITLE: &str = "Plan the release (Branch)";
/// The person's own title for the desk, given with `/rename`.
pub const OWN_TITLE: &str = "Release desk";

/// Where the bridge the test plays says its Claude Code's settings point to.
const RENDEZVOUS: &str = "/fake/s.json";

/// A conversation that is open.
pub struct Open {
    pub host: String,
    pub run: u32,
    pub chat: ChatRef,
}

pub struct Desk {
    pub served: Served,
    /// The account the person is in.
    account: &'static str,
    pub instance: InstanceId,
    pub project: String,
    /// How many Claude Codes ran so far.
    runs: u32,
    asked: Cell<u32>,
}

impl Desk {
    /// The desk goes by the person's own title, is pinned, and has both sub-sessions.
    pub async fn start() -> Self {
        let desk = Self::bare().await;
        desk.record(DESK, FIRST_WORDS, Some(OWN_TITLE));
        desk.record(OPEN, OPEN_WORDS, None);
        desk.record(CLOSED, "Write the notes", None);
        for session in [OPEN, CLOSED] {
            desk.link(session, Some(DESK)).await;
        }
        desk.pin(DESK).await;
        desk
    }

    /// The same, with `others` beside the account: the project's folder is theirs too, and so is
    /// every conversation of it.
    pub async fn beside(others: &[&'static str]) -> Self {
        let desk = Self::start().await;
        let run = &desk.served.run;
        for other in others {
            let made = ready_instance(&run.client, other).await.instance.id;
            share(&run.client, run.project.path(), made).await;
            lists_the_folder(&run.client, made).await;
        }
        desk
    }

    /// Nothing is there yet.
    pub async fn bare() -> Self {
        let daemon = at_home_in(TempDir::new().unwrap()).await;
        let served = Served::serve(Run::in_daemon(daemon).await).await;
        let id = account(&served.app, WORK).await;
        lists_the_folder(&served.app, id).await;
        let project = canonical(served.run.project.path());
        Self {
            served,
            account: WORK,
            instance: id,
            project: project.to_str().unwrap().to_owned(),
            runs: 0,
            asked: Cell::new(0),
        }
    }

    /// The person goes to `account`: what they do and see from now on, they do and see there.
    pub async fn goes_to(&mut self, account_name: &'static str) {
        self.account = account_name;
        self.instance = account(&self.served.app, account_name).await;
    }

    /// The person deletes `account_name`, with all that was kept in it.
    pub async fn delete_account(&self, account_name: &str) {
        let app = &self.served.app;
        let account = app.call::<method::InstanceGet>(target(account_name)).await;
        let account = account.unwrap().instance;
        let delete = DeleteInstance {
            id: account.id,
            confirm: account.command(),
            delete_proxy: false,
        };
        app.call::<method::InstanceDelete>(delete).await.unwrap();
    }

    fn target(&self) -> InstanceTarget {
        target(self.account)
    }

    pub async fn stop(self) {
        self.served.stop().await;
    }

    /// The app is quit and opened again: the daemon starts anew on what it kept, and nothing is
    /// open.
    pub async fn restart(self) -> Self {
        self.restart_after(|_| {}).await
    }

    /// The same, `change` having its data folder while no daemon runs.
    pub async fn restart_after(self, change: impl FnOnce(&Path)) -> Self {
        let Served { run, app } = self.served;
        drop(app);
        let Run {
            daemon,
            client,
            project,
            ctl,
        } = run;
        drop(client);
        let data = daemon.paths.data_dir().to_owned();
        let dir = daemon.stop().await;
        change(&data);
        let daemon = at_home_in(dir).await;
        let client = daemon.client().await;
        let served = Served::serve(Run {
            daemon,
            client,
            project,
            ctl,
        })
        .await;
        Self { served, ..self }
    }

    fn record_of(&self, session: &str) -> PathBuf {
        let library = self.served.run.daemon.home().join(".claude/projects");
        library
            .join(cm_conversations::project_key(&self.project))
            .join(format!("{session}.jsonl"))
    }

    fn write(&self, session: &str, rows: &[Value]) {
        let path = self.record_of(session);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let lines: String = rows.iter().map(|row| format!("{row}\n")).collect();
        std::fs::write(path, lines).unwrap();
    }

    /// A record of `session`, which `words` began, called `title` with `/rename`.
    pub fn record(&self, session: &str, words: &str, title: Option<&str>) {
        let mut rows = vec![user_row(session, &self.project, words, None)];
        rows.extend(title.map(|title| title_row(session, title)));
        self.write(session, &rows);
    }

    /// The record of `copy`, as Claude Code writes it of `original` for another account. It
    /// begins in `folder`: where the work was by the last compaction.
    pub fn record_copy(&self, original: &str, copy: &str, folder: &str) {
        let owner = json!({"type": "session-owner", "sessionId": copy,
            "accountUuid": "bbbbbbbb-1111-4111-8111-111111111111",
            "organizationUuid": "bbbbbbbb-2222-4222-8222-222222222222"});
        let (words, title) = made_of(copy);
        let rows = [
            owner.clone(),
            user_row(copy, folder, words, Some(original)),
            title_row(copy, title),
            json!({"type": "agent-name", "agentName": title, "sessionId": copy}),
            owner,
        ];
        self.write(copy, &rows);
    }

    /// The person calls `session` so with `/rename`.
    pub fn renamed(&self, session: &str, title: &str) {
        let path = self.record_of(session);
        let mut rows = std::fs::read_to_string(&path).unwrap();
        rows.push_str(&format!("{}\n", title_row(session, title)));
        std::fs::write(path, rows).unwrap();
    }

    pub async fn link(&self, session: &str, parent: Option<&str>) {
        let link = LinkConversation {
            instance: self.account.into(),
            session: session.into(),
            parent: parent.map(str::to_owned),
            title: None,
        };
        let app = &self.served.app;
        app.call::<method::ConversationsLink>(link).await.unwrap();
    }

    pub async fn pin(&self, session: &str) {
        let pin = json!({"instance": self.account, "session": session, "pinned": true});
        self.served
            .app
            .call::<method::ConversationsPin>(serde_json::from_value(pin).unwrap())
            .await
            .unwrap();
    }

    /// The person deletes `session`, whose record goes too. This Linux has none to remove, so
    /// that one the app keeps nothing of is not found.
    pub async fn delete(&self, session: &str) {
        let conversation = DeleteConversation {
            instance: self.account.into(),
            session: session.into(),
            stop: true,
        };
        let app = &self.served.app;
        let deleted = app.call::<method::ConversationsDelete>(conversation).await;
        if let Err(error) = deleted {
            assert_eq!(error.code, ErrorCode::NotFound, "{error:?}");
        }
        std::fs::remove_file(self.record_of(session)).unwrap();
    }

    /// Whether the account keeps anything of `session` as a copy.
    pub fn is_kept_as_copy(&self, session: &str) -> bool {
        let store = Store::open(&self.served.run.daemon.paths.state_db()).unwrap();
        let copy = store.conversation_copy(self.instance, session).unwrap();
        copy.is_some_and(|copy| !copy.is_anothers)
    }

    /// The person gives `session` a title in the app.
    pub async fn call(&self, session: &str, title: &str) {
        let name = json!({"instance": self.account, "session": session, "title": title});
        self.served
            .app
            .call::<method::ConversationsRename>(serde_json::from_value(name).unwrap())
            .await
            .unwrap();
    }

    pub async fn labels(&self) -> Vec<ConversationLabel> {
        let app = &self.served.app;
        let labels = app.call::<method::ConversationsLabels>(self.target());
        let labels = labels.await;
        labels.unwrap().labels
    }

    /// The pinned ones, in their order.
    pub async fn pinned(&self) -> Vec<String> {
        let mut labels = self.labels().await;
        labels.retain(|label| label.pinned);
        labels.into_iter().map(|label| label.session).collect()
    }

    pub async fn index(&self) -> ConversationIndex {
        let app = &self.served.app;
        let index = app.call::<method::ConversationsIndex>(self.target());
        let index = index.await;
        index.unwrap()
    }

    pub async fn listed(&self, session: &str) -> IndexedConversation {
        let index = self.index().await;
        let mut found = index.conversations.into_iter();
        found
            .find(|found| found.session == session)
            .unwrap_or_else(|| panic!("{session} is not listed"))
    }

    /// Those the account's list has under `session`.
    pub async fn children(&self, session: &str) -> Vec<String> {
        let index = self.index().await;
        let of = |parent: Option<&str>| parent == Some(session);
        let children = index.conversations.into_iter();
        let mut children: Vec<String> = children
            .filter(|found| of(found.parent.as_deref()))
            .map(|found| found.session)
            .collect();
        children.sort();
        children
    }

    /// Takes `session` up; its Claude Code says it is in it.
    pub async fn open(&mut self, session: &str) -> Open {
        let chat = self.take_up(session, false).await;
        self.served.hello(&chat.host, chat.run, session).await;
        chat
    }

    /// Takes `session` up, which another account started: Claude Code asks whose it is, and says
    /// meanwhile that it is in it.
    pub async fn open_asked(&mut self, session: &str) -> Open {
        let chat = self.take_up(session, false).await;
        self.asks_whose(&chat).await;
        self.is_up(&chat, session).await;
        chat
    }

    /// The plugin of `chat` says hello, naming `session`.
    pub async fn is_up(&self, chat: &Open, session: &str) {
        let before = self.sent(chat, "read_modes").len();
        self.served.run.say(&chat.host, &[hello(session)]);
        eventually(|| async { self.sent(chat, "read_modes").len() > before }).await;
    }

    /// The person gives the Claude Code of `chat` full access, for which another one starts in
    /// its place.
    pub async fn starts_again(&mut self, chat: Open) -> Open {
        // Its host says what it goes by a moment before the service takes anything under that.
        eventually(|| async { self.stands(&chat).await.is_some() }).await;
        let now = self.now(&chat).await;
        let full = json!({"kind": "setMode", "mode": "bypass", "confirmDangerous": true});
        self.served.command(&now, "full", full, None).await.unwrap();
        self.has_begun().await;
        Open {
            run: self.runs,
            ..chat
        }
    }

    /// The person closes every tab: nothing is left of the hosts.
    pub async fn close_tabs(&self) {
        for host in self.hosts().await {
            let app = &self.served.app;
            let ended = app.call::<method::ChatHostEnd>(ChatHostTarget { host });
            ended.await.unwrap();
        }
        eventually(|| async { self.hosts().await.is_empty() }).await;
    }

    /// The Claude Code of `chat` ends; its tab stays.
    pub async fn quit(&self, chat: &Open) {
        let exit = format!("claude-{}.exit", chat.run);
        std::fs::write(self.served.run.ctl_file(&exit), "0").unwrap();
        eventually(|| async {
            let hosts = self.served.run.hosts().await;
            let host = hosts.iter().find(|host| host.id == chat.host).unwrap();
            matches!(host.state, ChatHostState::Ended { .. })
        })
        .await;
    }

    pub async fn take_up(&mut self, session: &str, is_fork: bool) -> Open {
        let host = NewChatHost {
            instance: self.account.into(),
            cwd: self.project.clone(),
            record: ChatRecord(json!({"v": 2})),
            provider: None,
        };
        let host = self.served.app.call::<method::ChatHostCreate>(host);
        let host = host.await.unwrap().id;
        let start = json!({"resume": {"session": session, "isFork": is_fork}});
        let started = self.served.start_in(&host, start).await.unwrap();
        self.has_begun().await;
        Open {
            host,
            run: self.runs,
            chat: started.chat,
        }
    }

    /// The next Claude Code runs.
    async fn has_begun(&mut self) {
        self.runs += 1;
        let args = format!("claude-{}.args", self.runs);
        file_until(&self.served.run.ctl_file(&args), |args| !args.is_empty()).await;
    }

    /// While this file is there, the plugin of `chat` says that a dialog has the terminal's keys.
    fn held_keys(&self, chat: &Open) -> PathBuf {
        self.served.run.bridge(&chat.host).join("dialog")
    }

    /// The conversation `chat` is in now.
    pub async fn now(&self, chat: &Open) -> ChatRef {
        let hosts = self.served.run.hosts().await;
        let host = hosts.into_iter().find(|host| host.id == chat.host).unwrap();
        host.chat.unwrap_or_else(|| chat.chat.clone())
    }

    pub async fn until_in(&self, chat: &Open, session: &str) {
        eventually(|| async { self.now(chat).await.session == session }).await;
    }

    pub async fn desktop(&self, chat: &Open) -> ChatDesktop {
        let query = json!({"chat": self.now(chat).await});
        self.served
            .app
            .call::<method::ChatDesktopGet>(serde_json::from_value(query).unwrap())
            .await
            .unwrap()
    }

    /// Claude Code asks whose the conversation in `chat` is.
    pub async fn asks_whose(&self, chat: &Open) {
        std::fs::write(self.held_keys(chat), "").unwrap();
        self.served
            .run
            .screen(chat.run, "a-question", &recorded_question());
        eventually(|| async { self.desktop(chat).await.account_dialog.is_some() }).await;
    }

    /// The question is gone: the person answered it at the terminal.
    pub fn answered_whose(&self, chat: &Open) {
        std::fs::remove_file(self.held_keys(chat)).unwrap();
        self.served.run.screen(chat.run, "b-answered", PROMPT);
    }

    /// From now on Linux says that the Claude Code of `original` is in `copy`, made of it for
    /// another account.
    pub fn is_in_copy(&self, original: &str, copy: &str) {
        self.is_in_copy_after(original, copy, Duration::ZERO);
    }

    /// The same, where it takes Linux `time` to say so.
    pub fn is_in_copy_after(&self, original: &str, copy: &str, time: Duration) {
        self.linux_says(&[original, "", RENDEZVOUS], copy, time);
    }

    /// From now on Linux says so of `copy` itself.
    pub fn is_copy(&self, original: &str, copy: &str) {
        self.is_copy_after(original, copy, Duration::ZERO);
    }

    pub fn is_copy_after(&self, original: &str, copy: &str, time: Duration) {
        self.linux_says(&[original, copy, ""], copy, time);
    }

    fn linux_says(&self, words: &[&str], copy: &str, time: Duration) {
        let said = json!({"session": copy, "title": made_of(copy).1}).to_string();
        let data = self.served.run.daemon.paths.data_dir();
        answer_late_in_linux(data, self.instance, words, &said, time).unwrap();
    }

    /// The person, asked whose `original` in `chat` is, has it copied, and it goes on so: all that
    /// was kept of it went along.
    pub async fn copies(&self, chat: &Open, original: &str, copy: &str) {
        self.record_copy(original, copy, &self.project);
        self.goes_on(chat, original, copy).await;
    }

    /// The same, the record of the copy being there.
    pub async fn goes_on(&self, chat: &Open, original: &str, copy: &str) {
        self.is_in_copy(original, copy);
        self.answered_whose(chat);
        self.until_carried(chat, copy).await;
    }

    /// The desk is opened and copied.
    pub async fn open_copied(&mut self) -> Open {
        let desk = self.open_asked(DESK).await;
        self.copies(&desk, DESK, COPY).await;
        desk
    }

    /// `chat` goes on in `copy`, and nothing of what was kept of it before is on its way any more.
    pub async fn until_carried(&self, chat: &Open, copy: &str) {
        self.until_in(chat, copy).await;
        eventually(|| async {
            let kept = self.kept(chat);
            let now = kept["chats"].as_array().and_then(|chats| chats.last());
            now.is_some_and(|now| now == copy) && kept.get("copied").is_none()
        })
        .await;
    }

    /// A turn of `chat` in `session`, begun by `message`, as the plugin tells of one: the words
    /// are taken, the record holds them, and the turn starts.
    pub fn turn(&self, chat: &Open, session: &str, message: &str, reply: &str) {
        let number = self.asked.replace(self.asked.get() + 1);
        let turn = format!("t{number}");
        let kept = format!("feb293a1-8e40-4e78-aec0-{number:012}");
        let events = [
            person(message),
            json!({"kind": "user_ref", "ref": kept, "text": message}),
            json!({"kind": "user_read", "text": message}),
            turn_start(&turn, session),
            json!({"kind": "text", "turn": turn, "block": format!("b-{turn}"), "text": reply}),
            json!({"kind": "turn_end", "turn": turn, "reason": "end_turn", "detail": ""}),
        ];
        self.says(chat, events);
    }

    /// The daemon heard the last turn of `chat` to its end, which `reply` was the answer of.
    pub async fn until_answered(&self, chat: &Open, reply: &str) {
        eventually(|| async {
            let now = self.stands(chat).await;
            now.is_some_and(|now| {
                now.last_line.as_deref() == Some(reply) && now.status.turn_started_at.is_none()
            })
        })
        .await;
    }

    /// The person clears the conversation in `chat`, which goes on as `next`.
    pub async fn clears(&self, chat: &Open, next: &str) {
        let cleared = json!({"kind": "command_output", "name": "clear", "args": "", "text": ""});
        self.says(chat, [cleared]);
        self.turn(chat, next, "Something else", "Gladly.");
        self.until_in(chat, next).await;
    }

    pub fn says(&self, chat: &Open, events: impl IntoIterator<Item = Value>) {
        let lines: Vec<Value> = events.into_iter().map(event).collect();
        self.served.run.say(&chat.host, &lines);
    }

    pub fn sent(&self, chat: &Open, kind: &str) -> Vec<Value> {
        let file = self.served.run.bridge(&chat.host).join("commands.jsonl");
        let mut commands = parse_lines(&std::fs::read(file).unwrap_or_default());
        commands.retain(|command| command["type"] == kind);
        commands
    }

    /// The groups that `session` was named a member of the notes of, by the plugin of `chat`.
    pub fn notes_of(&self, chat: &Open, session: &str) -> Vec<String> {
        let mut named = self.sent(chat, "notes_member");
        named.retain(|named| named["session"] == session);
        let group = |named: &Value| named["group"].as_str().unwrap().to_owned();
        let mut groups: Vec<String> = named.iter().map(group).collect();
        groups.dedup();
        groups
    }

    /// What was put into the box of `chat` and sent.
    pub fn given(&self, chat: &Open) -> Vec<String> {
        // Not the looks at what the box holds.
        let mut fills = self.sent(chat, "fill_prompt");
        fills.retain(|fill| fill["over"].is_null());
        let text = |fill: &Value| fill["text"].as_str().unwrap().to_owned();
        fills.iter().map(text).collect()
    }

    /// How often Enter was pressed in the terminal of `chat`.
    pub fn entered(&self, chat: &Open) -> usize {
        let typed = self
            .served
            .run
            .ctl_file(&format!("claude-{}.input", chat.run));
        let typed = std::fs::read(typed).unwrap_or_default();
        typed.iter().filter(|key| **key == b'\r').count()
    }

    /// The Claude of `chat` uses one of the app's tools: the request's id.
    pub fn asks(&self, chat: &Open, kind: &str, tool: &str, input: Value) -> String {
        let id = format!("r-{}", self.asked.replace(self.asked.get() + 1));
        let line = json!({"type": "permission", "id": id, "kind": kind,
            "tool": format!("mcp__cm__{tool}"), "input": input});
        self.served.run.say(&chat.host, &[line]);
        id
    }

    pub async fn answer(&self, chat: &Open, id: &str) -> Value {
        let found = || {
            let mut answers = self.sent(chat, "answer").into_iter();
            answers.find(|answer| answer["id"] == id)
        };
        eventually(|| async { found().is_some() }).await;
        found().unwrap()
    }

    /// What `list_sessions` gives the Claude of `chat`: the ids of its sub-sessions that have a
    /// tab, and the group whose notes it shares with them, if any.
    pub async fn sub_sessions(&self, chat: &Open) -> (Vec<String>, Option<String>) {
        let before = self.sent(chat, "notes_folder").len();
        let id = self.asks(chat, "sessions", "list_sessions", json!({}));
        let group = tokio::select! {
            group = self.finds_notes(chat, before) => Some(group),
            _ = self.answer(chat, &id) => None,
        };
        let answer = self.answer(chat, &id).await;
        let rows = answer["answers"]["sessions"].as_array().unwrap().iter();
        let mut ids: Vec<String> = rows
            .map(|row| row["id"].as_str().unwrap().to_owned())
            .collect();
        ids.sort();
        (ids, group)
    }

    /// The plugin of `chat` is asked for a group's notes, after `before` such questions, and says
    /// where they are: that group.
    async fn finds_notes(&self, chat: &Open, before: usize) -> String {
        eventually(|| async { self.sent(chat, "notes_folder").len() > before }).await;
        let asked = self.sent(chat, "notes_folder").pop().unwrap();
        let group = asked["group"].as_str().unwrap().to_owned();
        let path = format!("/home/me/.local/share/claude-manager/session-notes/{group}");
        let line = json!({"type": "notes_folder", "requestId": asked["requestId"], "path": path});
        self.served.run.say(&chat.host, &[line]);
        group
    }

    /// The Claude of `chat` sends `message` to `session`: whether it may.
    pub async fn tells(&self, chat: &Open, session: &str, message: &str) -> bool {
        let input = json!({"session": session, "message": message});
        let id = self.asks(chat, "session_message", "send_to_session", input);
        self.answer(chat, &id).await["decision"] == "allow"
    }

    /// The person has the Claude of `chat` start a sub-session, which comes up: it, and the group
    /// whose notes it was given.
    pub async fn starts_one(&mut self, chat: &Open) -> (Open, String) {
        let asked = self.sent(chat, "notes_folder").len();
        let before: Vec<String> = self.hosts().await;
        let input = json!({"title": "Check the links", "prompt": "Check every link",
            "context": "Read CLAUDE.md first.", "worktree": false, "folder": null,
            "isAsked": true});
        let id = self.asks(chat, "session", "start_session", input);
        let card = format!("request-{id}");
        let action = json!({"kind": "answer", "card": card,
            "answer": {"kind": "subSession", "isStarted": true}});
        eventually(|| self.is_card_shown(chat, &card)).await;
        let now = self.now(chat).await;
        let (pressed, group) = tokio::join!(
            self.served.command(&now, &id, action, None),
            self.finds_notes(chat, asked)
        );
        pressed.unwrap();
        let answer = self.answer(chat, &id).await;
        let session = answer["answers"]["id"].as_str().unwrap().to_owned();
        self.runs += 1;
        let mut hosts = self.hosts().await;
        hosts.retain(|host| !before.contains(host));
        let host = hosts.pop().unwrap();
        self.served.hello(&host, self.runs, &session).await;
        self.record(&session, "Check every link", None);
        let instance = now.instance;
        let child = Open {
            host,
            run: self.runs,
            chat: ChatRef { instance, session },
        };
        (child, group)
    }

    async fn hosts(&self) -> Vec<String> {
        let hosts = self.served.run.hosts().await.into_iter();
        hosts.map(|host| host.id).collect()
    }

    /// Where the conversation in `chat` stands, once it has one.
    pub async fn stands(&self, chat: &Open) -> Option<ChatNow> {
        let data = self.served.run.daemon.paths.data_dir();
        let now = self.now(chat).await;
        cm_daemon::testing::chat_now(data, &now).await?.ok()
    }

    async fn is_card_shown(&self, chat: &Open, card: &str) -> bool {
        let now = self.stands(chat).await;
        now.is_some_and(|now| now.cards.iter().any(|waiting| waiting.card == card))
    }

    /// What the bridge of `chat` reads in the record of `session` once it is asked for its title.
    pub async fn reads_title(&self, chat: &Open, session: &str, title: &str) {
        let asked = || {
            let mut asked = self.sent(chat, "read_title").into_iter();
            asked.rfind(|asked| asked["id"] == session)
        };
        eventually(|| async { asked().is_some() }).await;
        let line = json!({"type": "session_title", "requestId": asked().unwrap()["requestId"],
            "id": session, "title": title, "isCustom": true});
        self.served.run.say(&chat.host, &[line]);
    }

    /// What the host of `chat` keeps of its conversation.
    pub fn kept(&self, chat: &Open) -> Value {
        let file = kept_at(self.served.run.daemon.paths.data_dir(), chat);
        serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap()
    }
}

/// Whether the store in the daemon's `data` turns away what is to be kept of a copy.
pub fn refuses_copies(data: &Path, is_so: bool) {
    let change = if is_so {
        "CREATE TRIGGER no_copies BEFORE INSERT ON conversation_copies \
         BEGIN SELECT RAISE(ABORT, 'not now'); END"
    } else {
        "DROP TRIGGER no_copies"
    };
    let store = rusqlite::Connection::open(data.join("state.db")).unwrap();
    store.busy_timeout(Duration::from_secs(10)).unwrap();
    store.execute_batch(change).unwrap();
}

fn kept_at(data: &Path, chat: &Open) -> PathBuf {
    let host = data.join("chats").join(&chat.host);
    host.join("conversation.json")
}

/// What the host of `chat`, which nothing runs in, keeps in the daemon's `data` where the desk
/// went on in its copy, and nothing of what was kept of it went along yet.
pub fn went_on_only(data: &Path, chat: &Open) {
    let file = kept_at(data, chat);
    let mut kept: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    kept["chats"] = json!([DESK, COPY]);
    kept["resume"] = json!(COPY);
    kept["copied"] = json!([{"from": DESK, "session": COPY, "madeTitle": MADE_TITLE}]);
    std::fs::write(file, kept.to_string()).unwrap();
}

fn target(account: &str) -> InstanceTarget {
    InstanceTarget {
        instance: account.into(),
    }
}

async fn account(app: &Client, name: &str) -> InstanceId {
    let view = app.call::<method::InstanceGet>(target(name)).await;
    view.unwrap().instance.id
}

/// The conversations of its shared folders are the account's too.
async fn lists_the_folder(app: &Client, id: InstanceId) {
    let patch = InstancePatch {
        sync_host_sessions: Some(true),
        ..InstancePatch::default()
    };
    let synced = app.call::<method::InstanceUpdate>(UpdateInstance { id, patch });
    synced.await.unwrap();
}

/// A row of a record; `from` is the conversation it was copied from.
fn user_row(session: &str, cwd: &str, words: &str, from: Option<&str>) -> Value {
    let uuid = "feb293a1-8e40-4e78-aec0-360c354329cf";
    let mut row = json!({"type": "user", "uuid": uuid, "parentUuid": null, "sessionId": session,
        "cwd": cwd, "timestamp": "2026-11-17T08:00:00.000Z", "entrypoint": "cli",
        "message": {"role": "user", "content": words}});
    if let Some(from) = from {
        row["forkedFrom"] = json!({"sessionId": from, "messageUuid": uuid});
    }
    row
}

fn title_row(session: &str, title: &str) -> Value {
    json!({"type": "custom-title", "customTitle": title, "sessionId": session})
}

pub fn turn_start(turn: &str, session: &str) -> Value {
    json!({"kind": "turn_start", "turn": turn, "session": session})
}

pub fn person(text: &str) -> Value {
    json!({"kind": "user", "text": text, "origin": "composer", "images": 0})
}

/// The first words `copy` holds, and what Claude Code calls it after them.
fn made_of(copy: &str) -> (&'static str, &'static str) {
    match copy {
        OPEN_COPY => (OPEN_WORDS, "Fix CI (Branch)"),
        LATER_COPY => (FIRST_WORDS, "Plan the release (Branch 2)"),
        _ => (FIRST_WORDS, MADE_TITLE),
    }
}
