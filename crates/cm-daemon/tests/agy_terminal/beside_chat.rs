//! A conversation that is open in the app goes on in a terminal and comes back: one agy has it at
//! any time. The app's own is a scripted one.

use std::path::Path;
use std::time::Duration;

use cm_client::{ChatWatchItem, ConnectOptions, attach, watch_chat};
use cm_daemon::testing::{
    AgyOpen, AgyTalk, ScriptedConversation, ScriptedRunners, ready_and_hello, script_chats,
};
use cm_proto::chat::{ChatOpened, ChatRef, ChatStarted, ConversationState};
use cm_proto::{
    ApiError, ChatHostEndedBy, ChatHostQuery, ChatHostState, ChatRecord, ClientKind, DesktopViewer,
    ErrorCode, NewChatHost, ViewerPlace, WatchChat, method,
};
use jiff::Timestamp;
use serde_json::{Value, json};
use tempfile::TempDir;

use crate::common::agy::{AGY, Work};
use crate::common::{canonical, eventually};
use crate::{
    BY_ANOTHER, BY_HAND, FIRST, asking_for, open, open_over, place, until_open, with_conversations,
};

const CONVERSATION: [&str; 2] = ["--conversation", FIRST];

struct Chats {
    work: Work,
    folder: TempDir,
    runners: ScriptedRunners,
}

/// A tab with the conversation, which a scripted agy runs.
struct Tab {
    host: String,
    script: ScriptedConversation,
}

impl Chats {
    async fn new() -> Self {
        let (work, folder) = with_conversations().await;
        let (kept, tick) = (Duration::from_mins(1), Duration::from_millis(100));
        let runners = script_chats(work.daemon.paths.data_dir(), kept, tick).unwrap();
        Self {
            work,
            folder,
            runners,
        }
    }

    async fn host(&self) -> String {
        let new = NewChatHost {
            instance: self.work.id.to_string(),
            cwd: self.folder.path().to_str().unwrap().into(),
            record: ChatRecord(json!({ "v": 2, "tab": "t1" })),
            provider: Some(AGY),
        };
        let host = self.work.window.call::<method::ChatHostCreate>(new).await;
        host.unwrap().id
    }

    async fn take_up(&self, host: &str) -> Result<ChatStarted, ApiError> {
        let folder = canonical(self.folder.path());
        let start = json!({
            "instance": self.work.id.to_string(), "folder": folder, "key": format!("start-{host}"),
            "host": host, "resume": { "session": FIRST, "isFork": false },
        });
        let start = serde_json::from_value(start).unwrap();
        self.work.window.call::<method::ChatStart>(start).await
    }

    async fn tab(&self) -> Tab {
        let host = self.host().await;
        self.take_up(&host).await.unwrap();
        let script = self.runners.conversation(&host).unwrap();
        script.lines(ready_and_hello());
        Tab { host, script }
    }

    async fn state(&self, tab: &Tab) -> ChatHostState {
        let every = ChatHostQuery::default();
        let hosts = self.work.window.call::<method::ChatHostList>(every).await;
        let mut hosts = hosts.unwrap().into_iter();
        hosts.find(|shown| shown.id == tab.host).unwrap().state
    }

    /// Resolves once the app's own answers in it.
    async fn until_at_work(&self) {
        let options = ConnectOptions::existing(ClientKind::Gui, self.work.daemon.paths.socket());
        eventually(|| async {
            let watch = WatchChat {
                chat: ChatRef {
                    instance: self.work.id.to_string().parse().unwrap(),
                    session: FIRST.into(),
                },
                epoch: None,
                after: None,
                viewer: DesktopViewer {
                    window: "main".into(),
                    place: ViewerPlace::Tab,
                },
            };
            let mut watch = watch_chat(&options, watch).await.unwrap();
            match watch.next_item().await.unwrap() {
                ChatWatchItem::Opened(ChatOpened::Snapshot(shown)) => {
                    shown.status.state == ConversationState::Replying
                }
                other => panic!("not a snapshot: {other:?}"),
            }
        })
        .await;
    }

    /// Somebody said this in it, wherever.
    fn say(&self, words: &str) {
        let update = json!({ "update": {
            "sessionUpdate": "agent_message_chunk", "messageId": "step-1",
            "content": { "type": "text", "text": words },
        } });
        self.work.guest().put_conversation(AgyTalk {
            id: FIRST.into(),
            cwd: self.folder.path().to_str().unwrap().into(),
            words: Some("Fix the login page".into()),
            told: vec![update],
            steps: vec![
                (0, Timestamp::UNIX_EPOCH, true),
                (1, Timestamp::UNIX_EPOCH, false),
            ],
            ..AgyTalk::default()
        });
    }

    /// Whether what is kept of it on this computer says `words`.
    fn is_kept(&self, words: &str) -> bool {
        let account = self.work.daemon.paths.instance_dir(self.work.id);
        let kept = walk(&account.join("agy-conversations"));
        kept.iter().any(|text| text.contains(words))
    }
}

/// What the files below `folder` say.
fn walk(folder: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(folder) else {
        return Vec::new();
    };
    let below = entries.flat_map(|entry| {
        let path = entry.unwrap().path();
        if path.is_dir() {
            return walk(&path);
        }
        let text = std::fs::read(&path).unwrap();
        vec![String::from_utf8_lossy(&text).into_owned()]
    });
    below.collect()
}

const fn ended(ended_by: ChatHostEndedBy) -> ChatHostState {
    ChatHostState::Ended { ended_by }
}

fn turn_starts() -> Value {
    json!({ "type": "event", "event": { "kind": "turn_start", "turn": "1" } })
}

#[tokio::test]
async fn an_idle_one_moves_over_and_comes_back_with_what_was_said_there() {
    let chats = Chats::new().await;
    let tab = chats.tab().await;
    assert_eq!(chats.state(&tab).await, ChatHostState::Live);

    let terminal = open(&chats.work, &chats.folder, &CONVERSATION)
        .await
        .unwrap();
    assert!(tab.script.is_closed(), "the app's own ended first");
    assert_eq!(chats.state(&tab).await, ended(ChatHostEndedBy::Terminal));

    // No window, no other tab and no message takes it from there, and none waits to.
    let other = chats.host().await;
    let refused = chats.take_up(&other).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConversationInUse, "{refused}");
    assert_eq!(refused.param("place"), Some("terminal"));
    assert_eq!(chats.runners.count(), 1);

    let said = "Said in the terminal.";
    chats.say(said);
    drop(terminal);
    eventually(|| async { chats.state(&tab).await == ended(ChatHostEndedBy::Exited) }).await;
    assert!(chats.is_kept(said), "whoever goes back finds it there");

    let again = chats.tab().await;
    assert_eq!(chats.state(&again).await, ChatHostState::Live);
    chats.work.daemon.stop().await;
}

#[tokio::test]
async fn work_in_it_ends_only_where_the_person_agreed() {
    let chats = Chats::new().await;
    let tab = chats.tab().await;
    tab.script.line(turn_starts());
    chats.until_at_work().await;

    let refused = open(&chats.work, &chats.folder, &CONVERSATION).await;
    let Err(error) = refused else {
        panic!("it opened over the app's work");
    };
    assert_eq!(error.code, ErrorCode::ConversationInUse, "{error}");
    assert_eq!(error.param("atWork"), Some("true"));
    assert_eq!(chats.state(&tab).await, ChatHostState::Live);
    assert!(!tab.script.is_closed());

    let agreed = open_over(&chats.work, &chats.folder, &CONVERSATION, true).await;
    assert!(agreed.is_ok(), "{:?}", agreed.err());
    assert_eq!(chats.state(&tab).await, ended(ChatHostEndedBy::Terminal));
    chats.work.daemon.stop().await;
}

/// Somebody went on in it, say from the phone, after the terminal asked and before it opens.
#[tokio::test]
async fn work_that_begins_while_the_terminal_waits_is_not_cut_off() {
    let chats = Chats::new().await;
    let tab = chats.tab().await;
    chats.work.guest().hold_back(true);
    let asked = asking_for(&chats.work, &chats.folder, &CONVERSATION);
    let accepted = attach(&chats.work.daemon.options(), asked).await;
    tab.script.line(turn_starts());
    chats.until_at_work().await;
    chats.work.guest().hold_back(false);

    let refused = until_open(accepted.unwrap()).await;
    let Err(error) = refused else {
        panic!("it opened over the app's work");
    };
    assert_eq!(error.param("atWork"), Some("true"), "{error}");
    assert_eq!(chats.state(&tab).await, ChatHostState::Live);
    assert!(!tab.script.is_closed());
    chats.work.daemon.stop().await;
}

/// The app's own ended, and what it left running still has the conversation: no terminal opens,
/// and the tab can take it up again.
#[tokio::test]
async fn one_that_stays_open_is_not_opened_twice_and_not_lost() {
    let chats = Chats::new().await;
    let tab = chats.tab().await;
    chats.work.guest().open_conversation(FIRST, BY_ANOTHER);
    let refused = open(&chats.work, &chats.folder, &CONVERSATION).await;
    assert_eq!(place(refused), "linux");
    assert_eq!(chats.state(&tab).await, ended(ChatHostEndedBy::Exited));

    chats
        .work
        .guest()
        .open_conversation(FIRST, AgyOpen::default());
    let again = chats.tab().await;
    assert_eq!(chats.state(&again).await, ChatHostState::Live);
    chats.work.daemon.stop().await;
}

/// Nobody opened that terminal through the app, so only its Linux knows of it.
#[tokio::test]
async fn one_somebody_opened_by_hand_is_not_taken_up_here() {
    let chats = Chats::new().await;
    chats.work.guest().open_conversation(FIRST, BY_HAND);
    let host = chats.host().await;
    let refused = chats.take_up(&host).await.unwrap_err();
    assert_eq!(refused.param("place"), Some("terminal"), "{refused}");
    assert_eq!(chats.runners.count(), 0);

    chats
        .work
        .guest()
        .open_conversation(FIRST, AgyOpen::default());
    chats.take_up(&host).await.unwrap();
    chats.work.daemon.stop().await;
}
