//! `conversations.continueInDesktop`: a conversation goes on in the account's Claude Desktop,
//! which a stand-in plays. What Claude Code has open in Linux and what Claude Desktop's log says
//! are the test's own words.

use cm_client::DesktopTunnel;
use cm_conversations::Registered;
use cm_daemon::testing::{
    answer_in_linux, give_to_the_crew, open_in_linux, opened_in_linux, ready_and_hello,
    start_for_plugin,
};
use cm_model::InstanceId;
use cm_proto::{
    ApiError, ChatHostEndedBy, ConversationTarget, DesktopAnswer, ErrorCode, OpenConversation,
    RunningTasksQuery, StartInstance, method,
};
use serde_json::{Value, json};

use crate::claude_desktop::{self, hand, next_link, registered};
use crate::common::{eventually, ready_instance, share};
use crate::replies::{person, record, sync_on};
use crate::support::{Chats, TICK, WAIT, event, permission, turn_end, turn_start};

const SESSION: &str = "0b7c6f2e-8d1a-4c3b-9e5f-1a2b3c4d5e6f";
const OTHER: &str = "1c8d7f3f-9e2b-4d4c-8f60-2b3c4d5e6f70";
/// The person's first message in a record.
const FIRST: &str = "00000000-0000-4000-8000-0000000000b1";

/// Chats whose account runs with its Claude Desktop open.
struct Desk {
    chats: Chats,
    app: DesktopTunnel,
}

impl Desk {
    async fn open() -> Self {
        Self::on(Chats::start().await).await
    }

    async fn on(chats: Chats) -> Self {
        let app = open_account(&chats, "Work", chats.instance).await;
        Self { chats, app }
    }

    /// What Claude Desktop's log will say of `session`.
    fn will_say(&self, session: &str, said: &Value) {
        let data = self.chats.daemon.paths.data_dir();
        let words = ["wait", session];
        answer_in_linux(data, self.chats.instance, &["mark"], "{}").unwrap();
        answer_in_linux(data, self.chats.instance, &words, &said.to_string()).unwrap();
    }

    fn open_in_linux(&self, open: Vec<Registered>) {
        open_in_linux(
            self.chats.daemon.paths.data_dir(),
            self.chats.instance,
            open,
        )
        .unwrap();
    }

    fn opened_in_linux(&self) -> Vec<Registered> {
        opened_in_linux(self.chats.daemon.paths.data_dir(), self.chats.instance).unwrap()
    }

    /// Hands `session` over, and what Claude Desktop answers; it got that link and no other.
    async fn hand(&mut self, session: &str, stop: bool) -> DesktopAnswer {
        let answer = hand(&self.chats.app, "Work", session, stop).await.unwrap();
        let link = next_link(&mut self.app).await;
        assert_eq!(link, format!("claude://resume?session={session}"));
        answer
    }

    async fn refused(&self, session: &str, stop: bool) -> ApiError {
        hand(&self.chats.app, "Work", session, stop)
            .await
            .unwrap_err()
    }

    /// `conversations.inUse`.
    async fn open_places(&self, session: &str) -> Vec<OpenConversation> {
        let target = ConversationTarget {
            session: session.into(),
        };
        let asked = self.chats.app.call::<method::ConversationsInUse>(target);
        asked.await.unwrap()
    }

    /// Claude Desktop's own Claude Code says in Linux that it has `session` open, and the person
    /// takes it up here all the same: the host it runs in.
    async fn taken_back(&self, session: &str) -> String {
        self.open_in_linux(vec![registered(11, session, "idle", true)]);
        let host = self.chats.host().await;
        let taking = async {
            while let Err(refused) = self.chats.try_start(&host, &take_over(session)).await {
                assert_eq!(refused.param("place"), Some("desktop"));
                tokio::time::sleep(TICK).await;
            }
        };
        tokio::time::timeout(WAIT, taking).await.unwrap();
        self.goes_on(&host);
        host
    }

    /// The `claude` a start in `host` got says that it is there.
    fn goes_on(&self, host: &str) {
        let script = self.chats.runners.conversation(host).unwrap();
        script.lines(ready_and_hello());
    }

    /// A start in `host` that takes `session` up without asking: why it is refused.
    async fn not_started(&self, host: &str, session: &str) -> ApiError {
        let start = self.chats.try_start(host, &resume(session, false)).await;
        let refused = start.unwrap_err();
        assert_eq!(refused.code, ErrorCode::ConversationInUse, "{refused:?}");
        refused
    }

    async fn close(self) {
        drop(self.app);
        self.chats.stop().await;
    }
}

/// Starts `account` and opens its Claude Desktop.
async fn open_account(chats: &Chats, account: &str, instance: InstanceId) -> DesktopTunnel {
    start_account(chats, account).await;
    claude_desktop::open(&chats.daemon, account, instance).await
}

async fn start_account(chats: &Chats, account: &str) {
    chats
        .cli
        .call::<method::InstanceStart>(StartInstance {
            instance: account.into(),
            wait: true,
        })
        .await
        .unwrap();
}

fn opened() -> Value {
    json!({"outcome": "opened"})
}

fn resume(session: &str, is_fork: bool) -> Value {
    json!({"resume": {"session": session, "isFork": is_fork}})
}

/// The person chose to take it up although it is open elsewhere.
fn take_over(session: &str) -> Value {
    json!({"resume": {"session": session, "isFork": false, "takeOver": true}})
}

#[tokio::test]
async fn a_conversation_ends_here_before_claude_desktop_gets_it() {
    let mut desk = Desk::open().await;
    let started = desk.chats.start_chat().await;
    let session = started.chat.session.clone();
    desk.will_say(&session, &opened());
    let taken = async {
        let link = next_link(&mut desk.app).await;
        (link, desk.chats.ended_by(&started.host).await)
    };
    let (answer, (link, ended)) =
        tokio::join!(hand(&desk.chats.app, "Work", &session, false), taken);
    assert_eq!(link, format!("claude://resume?session={session}"));
    assert!(ended.is_some(), "never two that write one record");
    assert_eq!(answer.unwrap(), DesktopAnswer::Opened);
    eventually(|| async { started.script.is_closed() }).await;
    assert_eq!(
        desk.chats.ended_by(&started.host).await,
        Some(ChatHostEndedBy::ClaudeDesktop),
        "its tab says where it went"
    );

    // The person takes it up here again, as any that ended.
    let again = desk.taken_back(&session).await;
    desk.will_say(&session, &opened());
    assert_eq!(desk.hand(&session, false).await, DesktopAnswer::Opened);
    assert_eq!(
        desk.chats.ended_by(&again).await,
        Some(ChatHostEndedBy::ClaudeDesktop)
    );
    desk.close().await;
}

#[tokio::test]
async fn nothing_takes_it_up_until_claude_desktops_own_claude_code_says_it_has_it() {
    let mut desk = Desk::open().await;
    let home = ready_instance(&desk.chats.cli, "Home").await.instance.id;
    let _homes = open_account(&desk.chats, "Home", home).await;
    let session = desk.chats.start_chat().await.chat.session;
    desk.will_say(&session, &opened());
    assert_eq!(desk.hand(&session, false).await, DesktopAnswer::Opened);
    assert!(desk.opened_in_linux().is_empty(), "it opened it just now");

    let host = desk.chats.host().await;
    let refused = desk.not_started(&host, &session).await;
    assert_eq!(refused.param("place"), Some("desktop"));
    // Taking it over does not cut in either: Claude Desktop would open it all the same.
    let taken = desk.chats.try_start(&host, &take_over(&session)).await;
    assert_eq!(taken.unwrap_err().param("place"), Some("desktop"));
    let refused = hand(&desk.chats.app, "Home", &session, true).await;
    let refused = refused.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConversationInUse);
    assert_eq!(refused.param("name"), Some("Work"));
    // So that the person is asked first, as about any that is open there.
    let there = [OpenConversation {
        instance: Some(desk.chats.instance),
        busy: false,
        desktop: true,
    }];
    assert_eq!(desk.open_places(&session).await, there);

    desk.taken_back(&session).await;
    assert_eq!(desk.open_places(&session).await, there);
    desk.close().await;
}

#[tokio::test]
async fn a_claude_desktop_that_quits_keeps_nothing_from_going_on_here() {
    let mut desk = Desk::open().await;
    let session = desk.chats.start_chat().await.chat.session;
    desk.will_say(&session, &opened());
    assert_eq!(desk.hand(&session, false).await, DesktopAnswer::Opened);
    let Desk { chats, app } = desk;
    drop(app);
    let host = chats.host().await;
    eventually(|| async {
        chats
            .try_start(&host, &resume(&session, false))
            .await
            .is_ok()
    })
    .await;
    chats.stop().await;
}

#[tokio::test]
async fn nothing_here_takes_it_up_while_claude_desktop_is_handed_it() {
    let mut desk = Desk::open().await;
    let started = desk.chats.start_chat().await;
    let session = started.chat.session.clone();
    let host = desk.chats.host().await;
    let meanwhile = async {
        next_link(&mut desk.app).await;
        let refused = desk.chats.try_start(&host, &resume(&session, false)).await;
        assert_eq!(refused.unwrap_err().param("place"), Some("desktop"));
        // A copy writes in a conversation of its own.
        let copied = desk.chats.try_start(&host, &resume(&session, true)).await;
        copied.unwrap();
        // Its log says nothing: the Claude Code that Claude Desktop started tells.
        let theirs = registered(11, &session, "idle", true);
        let data = desk.chats.daemon.paths.data_dir();
        open_in_linux(data, desk.chats.instance, vec![theirs]).unwrap();
    };
    let (answer, ()) = tokio::join!(hand(&desk.chats.app, "Work", &session, false), meanwhile);
    assert_eq!(answer.unwrap(), DesktopAnswer::Opened);
    desk.taken_back(&session).await;
    desk.close().await;
}

#[tokio::test]
async fn what_claude_desktop_has_open_starts_here_only_once_the_person_chose_to_take_it_over() {
    let desk = Desk::on(Chats::start_keeping(WAIT * 3).await).await;
    let started = desk.chats.start_chat().await;
    let session = started.chat.session.clone();
    // Ended here, it is still there to be read.
    started.script.ended();
    let work = desk.chats.instance.to_string();
    let host = desk.chats.host().await;
    for status in ["idle", "busy"] {
        desk.open_in_linux(vec![registered(11, &session, status, true)]);
        let refused = desk.not_started(&host, &session).await;
        assert_eq!(refused.param("place"), Some("openInDesktop"), "{status}");
        assert_eq!(refused.param("instance"), Some(work.as_str()));
    }
    assert!(!started.script.is_closed(), "nothing gave way to it");
    // A copy writes in a conversation of its own.
    let aside = desk.chats.host().await;
    let copied = desk.chats.try_start(&aside, &resume(&session, true)).await;
    copied.unwrap();

    let taken = desk.chats.try_start(&host, &take_over(&session)).await;
    assert_eq!(taken.unwrap().chat.session, session);
    assert!(started.script.is_closed());
    desk.goes_on(&host);
    // It runs here now: whoever takes it up joins that one.
    let again = desk.chats.host().await;
    let refused = desk.chats.try_start(&again, &take_over(&session)).await;
    assert_eq!(refused.unwrap_err().param("place"), Some("daemon"));
    desk.close().await;
}

#[tokio::test]
async fn only_an_account_that_sees_it_keeps_it_back_by_its_claude_desktop() {
    let desk = Desk::open().await;
    let chats = &desk.chats;
    let home = ready_instance(&chats.cli, "Home").await.instance.id;
    let _homes = open_account(chats, "Home", home).await;
    for account in [chats.instance, home] {
        sync_on(chats, account).await;
    }
    for session in [SESSION, OTHER] {
        record(chats, session, &[person(chats, FIRST, None, "hello")]);
    }
    // What a terminal has open, and another conversation, are nothing to Claude Desktop's.
    desk.open_in_linux(vec![
        registered(7, SESSION, "idle", false),
        registered(11, OTHER, "busy", true),
    ]);
    // Home's names the same id, which none of the records it reads here holds: the folder is
    // not shared with it.
    let homes = vec![registered(21, SESSION, "busy", true)];
    open_in_linux(chats.daemon.paths.data_dir(), home, homes).unwrap();
    let host = chats.host().await;
    let started = chats.try_start(&host, &resume(SESSION, false)).await;
    assert_eq!(started.unwrap().chat.session, SESSION);

    // Shared with it, Home's Claude Desktop writes in the same conversation.
    share(&chats.cli, chats.project.path(), home).await;
    desk.open_in_linux(Vec::new());
    let homes = vec![registered(21, OTHER, "idle", true)];
    open_in_linux(chats.daemon.paths.data_dir(), home, homes).unwrap();
    let host = chats.host().await;
    let refused = desk.not_started(&host, OTHER).await;
    assert_eq!(refused.param("place"), Some("openInDesktop"));
    assert_eq!(refused.param("instance"), Some(home.to_string().as_str()));
    desk.close().await;
}

#[tokio::test]
async fn what_is_at_work_ends_only_once_the_person_agreed() {
    let mut desk = Desk::open().await;
    let replying = desk.chats.start_chat().await;
    replying.script.lines([turn_start("t1")]);
    let asking = desk.chats.start_chat().await;
    asking.script.lines([turn_start("t1"), permission("p1")]);
    let in_background = desk.chats.start_chat().await;
    in_background.script.lines([
        turn_start("t1"),
        event(json!({ "kind": "tool_start", "id": "c1", "tool": "Agent",
            "input": { "description": "Read the parser", "run_in_background": true },
            "agent": null })),
        event(json!({ "kind": "agent_start", "tool": "c1", "agent": "a1",
            "description": "Read the parser", "type": "Explore", "isBackground": true,
            "parent": null })),
        turn_end("t1"),
    ]);
    let query = RunningTasksQuery {
        instance: desk.chats.chat_instance(),
    };
    eventually(|| async {
        let tasks = desk
            .chats
            .app
            .call::<method::ChatRunningTasksGet>(query.clone());
        !tasks.await.unwrap().is_empty()
    })
    .await;
    // A terminal's own Claude Code, which only Linux knows of: it waits for an answer, runs a
    // command in the background, or replies.
    for status in ["waiting", "shell", "busy"] {
        desk.open_in_linux(vec![registered(7, SESSION, status, false)]);
        let refused = desk.refused(SESSION, false).await;
        assert_eq!(refused.param("place"), Some("linux"), "{status}");
    }

    let ours = [&replying, &asking, &in_background];
    let sessions = ours.map(|started| started.chat.session.clone());
    for session in sessions.iter().map(String::as_str).chain([SESSION]) {
        let refused = desk.refused(session, false).await;
        assert_eq!(refused.code, ErrorCode::ConversationInUse, "{session}");
        assert_eq!(refused.param("place"), Some("linux"));
    }
    for started in ours {
        assert_eq!(desk.chats.ended_by(&started.host).await, None, "goes on");
    }
    assert_eq!(desk.opened_in_linux().len(), 1);

    for session in sessions.iter().map(String::as_str).chain([SESSION]) {
        desk.will_say(session, &opened());
        assert_eq!(desk.hand(session, true).await, DesktopAnswer::Opened);
    }
    for started in ours {
        assert_eq!(
            desk.chats.ended_by(&started.host).await,
            Some(ChatHostEndedBy::ClaudeDesktop)
        );
    }
    assert!(desk.opened_in_linux().is_empty());
    desk.close().await;
}

#[tokio::test]
async fn what_claude_desktop_has_open_already_is_left_alone() {
    let mut desk = Desk::open().await;
    let theirs = registered(11, SESSION, "busy", true);
    let another = registered(13, OTHER, "busy", false);
    let idle = registered(12, SESSION, "idle", false);
    desk.open_in_linux(vec![theirs.clone(), idle, another.clone()]);
    // Its log cannot be read: the Claude Code it runs tells that it has the conversation.
    assert_eq!(desk.hand(SESSION, false).await, DesktopAnswer::Opened);
    assert_eq!(desk.opened_in_linux(), [theirs, another]);
    desk.close().await;
}

#[tokio::test]
async fn why_claude_desktop_did_not_open_it_is_told_and_the_tab_only_ended() {
    let mut desk = Desk::open().await;
    let failed = |category: &str, error: &str| json!({"outcome": "failed", "category": category, "error": error});
    for (said, expected) in [
        (
            failed("running", "CliResumeRefusedError"),
            DesktopAnswer::AtWork,
        ),
        (failed("network", "Error"), DesktopAnswer::NotSignedIn),
        (
            failed("auth_expired", "Error"),
            DesktopAnswer::SignInExpired,
        ),
        (
            failed("other", "CliResumeRefusedError"),
            DesktopAnswer::Refused,
        ),
        (failed("other", "Error"), DesktopAnswer::Failed),
        (json!({"outcome": "declined"}), DesktopAnswer::Declined),
    ] {
        let started = desk.chats.start_chat().await;
        desk.will_say(&started.chat.session, &said);
        assert_eq!(desk.hand(&started.chat.session, false).await, expected);
        assert_eq!(
            desk.chats.ended_by(&started.host).await,
            Some(ChatHostEndedBy::Exited),
            "{said}"
        );
    }
    desk.close().await;
}

#[tokio::test]
async fn a_claude_desktop_that_quits_meanwhile_is_not_waited_for() {
    let Desk { chats, mut app } = Desk::open().await;
    let started = chats.start_chat().await;
    let session = started.chat.session.clone();
    let quit = async move {
        next_link(&mut app).await;
        drop(app);
    };
    let (answer, ()) = tokio::join!(hand(&chats.app, "Work", &session, false), quit);
    assert_eq!(answer.unwrap(), DesktopAnswer::Closed);
    assert_eq!(
        chats.ended_by(&started.host).await,
        Some(ChatHostEndedBy::Exited)
    );
    chats.stop().await;
}

#[tokio::test]
async fn nothing_ends_while_claude_desktop_is_not_open() {
    let chats = Chats::start().await;
    let started = chats.start_chat().await;
    let session = &started.chat.session;
    let stopped = hand(&chats.app, "Work", session, true).await.unwrap_err();
    assert_eq!(stopped.code, ErrorCode::InstanceNotRunning);
    start_account(&chats, "Work").await;
    for stop in [false, true] {
        let closed = hand(&chats.app, "Work", session, stop).await.unwrap_err();
        assert_eq!(closed.code, ErrorCode::NotFound);
        assert_eq!(closed.param("app"), Some("claude"));
    }
    // What the person must decide is asked before the app opens Claude Desktop for it.
    started.script.lines([turn_start("t1")]);
    let working = hand(&chats.app, "Work", session, false).await.unwrap_err();
    assert_eq!(working.code, ErrorCode::ConversationInUse);
    let closed = hand(&chats.app, "Work", session, true).await.unwrap_err();
    assert_eq!(closed.code, ErrorCode::NotFound);
    let malformed = hand(&chats.app, "Work", "../x", true).await.unwrap_err();
    assert_eq!(malformed.code, ErrorCode::InvalidRequest);
    assert_eq!(chats.ended_by(&started.host).await, None);
    chats.stop().await;
}

#[tokio::test]
async fn the_crews_never_go_and_a_plugins_only_once_its_claude_ended() {
    let mut desk = Desk::open().await;
    let data = desk.chats.daemon.paths.data_dir().to_owned();
    let crews = desk.chats.start_chat().await;
    give_to_the_crew(&data, &crews.chat.session).await.unwrap();
    let refused = desk.refused(&crews.chat.session, true).await;
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(refused.param("reason"), Some("crew"));
    assert_eq!(desk.chats.ended_by(&crews.host).await, None);

    let folder = desk.chats.folder();
    let plugins = start_for_plugin(&data, desk.chats.instance, &folder)
        .await
        .unwrap()
        .unwrap();
    let host = plugins.host.unwrap();
    let script = desk.chats.runners.conversation(&host).unwrap();
    script.lines(ready_and_hello());
    let session = plugins.chat.session.clone();
    let refused = desk.refused(&session, true).await;
    assert_eq!(refused.code, ErrorCode::InvalidRequest);
    assert_eq!(refused.param("reason"), Some("plugin"));
    // The person's now, but its claude still only reads: elsewhere it could do anything.
    let words = json!({"kind": "send", "text": "Go on"});
    desk.chats
        .command(&plugins.chat, "c1", words, None)
        .await
        .unwrap();
    let refused = desk.refused(&session, true).await;
    assert_eq!(refused.param("reason"), Some("plugin"));
    assert!(!script.is_closed());

    script.ended();
    desk.will_say(&session, &opened());
    assert_eq!(desk.hand(&session, false).await, DesktopAnswer::Opened);
    desk.close().await;
}

#[tokio::test]
async fn a_conversation_another_account_runs_stays_there() {
    let mut desk = Desk::open().await;
    let home = ready_instance(&desk.chats.cli, "Home").await.instance.id;
    let mut app = open_account(&desk.chats, "Home", home).await;
    let started = desk.chats.start_chat().await;
    let session = &started.chat.session;
    let refused = hand(&desk.chats.app, "Home", session, true)
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConversationInUse);
    assert_eq!(refused.param("place"), Some("account"));
    assert_eq!(refused.param("name"), Some("Work"));
    // A terminal of the other account, too.
    desk.open_in_linux(vec![registered(7, SESSION, "idle", false)]);
    let refused = hand(&desk.chats.app, "Home", SESSION, true)
        .await
        .unwrap_err();
    assert_eq!(refused.param("name"), Some("Work"));
    assert_eq!(desk.opened_in_linux().len(), 1);
    assert_eq!(desk.chats.ended_by(&started.host).await, None);

    // Nor does its Claude Desktop hear of what the other one is handed.
    desk.will_say(session, &opened());
    assert_eq!(desk.hand(session, false).await, DesktopAnswer::Opened);
    let nothing = tokio::time::timeout(crate::support::TICK, next_link(&mut app));
    assert!(nothing.await.is_err());
    drop(app);
    desk.close().await;
}
