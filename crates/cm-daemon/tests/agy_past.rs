//! Looking back at a conversation with Google's agy that nobody has open, against an in-process
//! daemon with the simulated runtime: one from a terminal too, while its Linux is off, and after
//! more was said in it.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::{ChatWatchItem, ConnectOptions, watch_chat};
use cm_daemon::testing::{self, AgyOpen, AgyTalk, ready_and_hello, script_chats};
use cm_proto::chat::{
    CannotResume, ChatImageQuery, ChatItem, ChatItemsPage, ChatItemsQuery, ChatOpened, ChatRef,
    ChatSnapshot, ItemBody, ItemTextQuery, Provider,
};
use cm_proto::{
    ApiError, ChatRecord, ClientKind, DesktopViewer, ErrorCode, NewChatHost, ViewerPlace,
    WatchChat, method,
};
use common::agy::{AGY, Work, ZOE};
use common::codex::{pass, start, stop, target};
use common::{canonical, eventually, project_dir, share};
use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tempfile::TempDir;

const TALK: &str = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const OTHER: &str = "1f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
const PAST: &str = "past 0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

struct Given {
    work: Work,
    _folder: TempDir,
    project: String,
}

/// Long ago enough for nobody to be typing any more.
fn at(second: u64) -> Timestamp {
    let second = i64::try_from(second).unwrap();
    Timestamp::from_second(1_760_000_000 + second).unwrap()
}

fn asked(words: &str) -> Value {
    json!({ "update": {
        "sessionUpdate": "user_message_chunk",
        "content": { "type": "text", "text": words },
    } })
}

fn answered(step: u64, words: &str) -> Value {
    json!({ "update": {
        "sessionUpdate": "agent_message_chunk",
        "messageId": format!("step-{step}"),
        "content": { "type": "text", "text": words },
    } })
}

fn words(items: &[ChatItem]) -> Vec<&str> {
    let said = items.iter().filter_map(|item| match &item.body {
        ItemBody::User { text, .. } | ItemBody::Assistant { text, .. } => Some(text.as_str()),
        _ => None,
    });
    said.collect()
}

impl Given {
    async fn new() -> Self {
        let work = Work::signed_in(ZOE).await;
        let folder = project_dir();
        share(&work.window, folder.path(), work.id).await;
        let project = canonical(folder.path()).to_str().unwrap().to_owned();
        Self {
            work,
            _folder: folder,
            project,
        }
    }

    /// What was said in a terminal: each message, then its answer, a minute apart.
    fn says(&self, id: &str, turns: &[(&str, &str)]) {
        let (mut told, mut steps) = (Vec::new(), Vec::new());
        for (step, (message, answer)) in (0..).step_by(2).zip(turns) {
            told.extend([asked(message), answered(step + 1, answer)]);
            steps.extend([
                (step, at(step * 60), true),
                (step + 1, at(step * 60 + 60), false),
            ]);
        }
        let last = steps.last().unwrap().1;
        self.work.guest().put_conversation(AgyTalk {
            id: id.into(),
            cwd: self.project.clone(),
            words: Some(turns[0].0.into()),
            created_at: at(0),
            updated_at: last,
            told,
            steps,
            ..AgyTalk::default()
        });
    }

    fn chat(&self, session: &str) -> ChatRef {
        ChatRef {
            instance: self.work.id.to_string().parse().unwrap(),
            session: session.into(),
        }
    }

    async fn until_listed(&self, count: usize) {
        eventually(|| async {
            let asked = target(self.work.id);
            let index = self.work.window.call::<method::ConversationsIndex>(asked);
            index.await.unwrap().conversations.len() == count
        })
        .await;
    }

    async fn open(&self, session: &str) -> Result<ChatSnapshot, ApiError> {
        let options = ConnectOptions::existing(ClientKind::Gui, self.work.daemon.paths.socket());
        let watch = WatchChat {
            chat: self.chat(session),
            epoch: None,
            after: None,
            viewer: DesktopViewer {
                window: "main".into(),
                place: ViewerPlace::Tab,
            },
        };
        let mut watch = watch_chat(&options, watch).await?;
        match watch.next_item().await.unwrap() {
            ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) => Ok(*snapshot),
            other => panic!("not a snapshot: {other:?}"),
        }
    }

    async fn page(&self, cursor: String, limit: u32) -> ChatItemsPage {
        let asked = ChatItemsQuery {
            chat: self.chat(TALK),
            cursor,
            limit: Some(limit),
        };
        self.work
            .window
            .call::<method::ChatItems>(asked)
            .await
            .unwrap()
    }

    fn times_read(&self) -> usize {
        let asked = self.work.guest().take_asked();
        asked.iter().filter(|asked| *asked == PAST).count()
    }
}

#[tokio::test]
async fn one_from_a_terminal_is_read_to_its_beginning() {
    let given = Given::new().await;
    let turns: Vec<(String, String)> = (0..150)
        .map(|turn| (format!("Question {turn}"), format!("Answer {turn}")))
        .collect();
    let turns: Vec<(&str, &str)> = turns.iter().map(|(a, b)| (&**a, &**b)).collect();
    given.says(TALK, &turns);
    given.until_listed(1).await;

    let shown = given.open(TALK).await.unwrap();
    assert_eq!(shown.provider, Provider::Antigravity);
    assert_eq!((&*shown.title, &shown.cwd), ("Question 0", &given.project));
    assert_eq!(shown.kept, None);
    assert_eq!(shown.status.cannot_resume, None);
    assert_eq!(words(&shown.items).last(), Some(&"Answer 149"));
    assert!(shown.items.iter().all(|item| item.at >= at(0)));
    let first = shown
        .items
        .iter()
        .find(|item| words(&[(*item).clone()]) == ["Question 149"]);
    assert_eq!(first.unwrap().at, at(298 * 60), "each has its own time");

    // Page by page, none twice and none left out.
    let told = |items: &[ChatItem]| {
        let told = words(items).into_iter().map(str::to_owned);
        told.collect::<Vec<_>>()
    };
    let (mut said, mut cursor) = (told(&shown.items), shown.earlier);
    assert!(cursor.is_some());
    while let Some(from) = cursor {
        let page = given.page(from, 30).await;
        assert!(!page.items.is_empty() && page.items.len() <= 30);
        said.splice(0..0, told(&page.items));
        cursor = page.earlier;
    }
    let all: Vec<&str> = turns.iter().flat_map(|(a, b)| [*a, *b]).collect();
    assert_eq!(said, all);
    assert_eq!(given.times_read(), 1, "agy was started again for a page");
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn what_was_read_is_there_while_linux_is_off_and_after_a_restart() {
    let given = Given::new().await;
    given.says(TALK, &[("Fix the login page", "Done.")]);
    given.says(OTHER, &[("Something else", "Fine.")]);
    given.until_listed(2).await;
    let shown = given.open(TALK).await.unwrap();
    // It is kept though nobody looked at it.
    eventually(|| async {
        let copy = given.work.daemon.paths.instance_dir(given.work.id);
        copy.join("agy-conversations")
            .join(OTHER)
            .join("stamp")
            .exists()
    })
    .await;
    stop(&given.work.window, given.work.id).await;
    let Given {
        work,
        _folder,
        project,
    } = given;
    let given = Given {
        work: work.restart().await,
        _folder,
        project,
    };
    let kept = given.open(TALK).await.unwrap();
    assert_eq!(kept.items, shown.items);
    assert_eq!(kept.title, "Fix the login page");
    assert!(kept.kept.is_some(), "it may lack what was said since");
    assert_eq!(kept.status.cannot_resume, None);
    let other = given.open(OTHER).await.unwrap();
    assert_eq!(words(&other.items), ["Something else", "Fine."]);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn what_was_said_in_a_terminal_since_is_there_the_next_time() {
    let given = Given::new().await;
    given.says(TALK, &[("Fix the login page", "Done.")]);
    given.until_listed(1).await;
    let first = given.open(TALK).await.unwrap();
    given.times_read();
    given.open(TALK).await.unwrap();
    assert_eq!(given.times_read(), 0, "nothing was said since");

    given.says(
        TALK,
        &[
            ("Fix the login page", "Done."),
            ("And the tests", "They pass."),
        ],
    );
    let again = given.open(TALK).await.unwrap();
    assert_eq!(given.times_read(), 1);
    let expected = ["Fix the login page", "Done.", "And the tests", "They pass."];
    assert_eq!(words(&again.items), expected);
    let ids = |shown: &ChatSnapshot| {
        let ids = shown.items.iter().map(|item| (item.id.clone(), item.at));
        ids.collect::<Vec<_>>()
    };
    let (before, after) = (ids(&first), ids(&again));
    assert_eq!(
        before,
        after[..before.len()],
        "what was there is called as before"
    );

    // Somebody took the last message back in the terminal and said another.
    given.says(
        TALK,
        &[
            ("Fix the login page", "Done."),
            ("And the docs", "Written."),
        ],
    );
    let other = given.open(TALK).await.unwrap();
    let expected = ["Fix the login page", "Done.", "And the docs", "Written."];
    assert_eq!(words(&other.items), expected);
    given.work.daemon.stop().await;
}

/// While Linux is off nothing can be read that was not before.
#[tokio::test]
async fn one_that_was_never_read_says_what_keeps_it_away() {
    let given = Given::new().await;
    given.says(TALK, &[("Fix the login page", "Done.")]);
    given.work.guest().hold_reading(true);
    given.until_listed(1).await;
    stop(&given.work.window, given.work.id).await;
    let refused = given.open(TALK).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::InstanceNotRunning);
    assert_eq!(
        refused.param("account"),
        Some(given.work.id.to_string().as_str())
    );
    given.work.guest().hold_reading(false);
    start(&given.work.window, given.work.id).await;
    eventually(|| async { given.open(TALK).await.is_ok() }).await;
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), ["Fix the login page", "Done."]);
    given.work.daemon.stop().await;
}

/// Its file is damaged: that is said, and not that the account's Linux is waited for.
#[tokio::test]
async fn one_that_agy_does_not_tell_is_not_waited_for() {
    let given = Given::new().await;
    given.says(TALK, &[("Fix the login page", "Done.")]);
    given.work.guest().hold_reading(true);
    given.until_listed(1).await;
    let refused = given.open(TALK).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ProviderFailed);
    assert_eq!(refused.param("provider"), Some(AGY.name()));
    given.work.guest().hold_reading(false);
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), ["Fix the login page", "Done."]);
    given.work.daemon.stop().await;
}

/// A later agy tells it in a way that this app does not know.
#[tokio::test]
async fn an_older_copy_says_so_where_nothing_new_can_be_read() {
    let given = Given::new().await;
    given.says(TALK, &[("Fix the login page", "Done.")]);
    given.until_listed(1).await;
    assert!(given.open(TALK).await.unwrap().kept.is_none());
    let told = json!({ "update": { "sessionUpdate": "told_another_way", "text": "More." } });
    given.work.guest().put_conversation(AgyTalk {
        id: TALK.into(),
        cwd: given.project.clone(),
        words: Some("Fix the login page".into()),
        created_at: at(0),
        updated_at: at(600),
        told: vec![told],
        ..AgyTalk::default()
    });
    for _ in 0..2 {
        let shown = given.open(TALK).await.unwrap();
        assert_eq!(words(&shown.items), ["Fix the login page", "Done."]);
        assert!(shown.kept.is_some(), "it may not be all there is");
    }
    given.work.daemon.stop().await;
}

/// Somebody went back in a terminal and left without a word: agy's record has all of it still, so
/// that nothing tells of it but its files, though the app itself was the last to write its copy.
#[tokio::test]
async fn what_was_taken_back_in_a_terminal_is_shown_no_more() {
    let given = Given::new().await;
    given.says(TALK, &[("One", "First."), ("Two", "Second.")]);
    given.until_listed(1).await;
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), ["One", "First.", "Two", "Second."]);
    let past = given.work.daemon.paths.instance_dir(given.work.id);
    let past = past.join(format!("agy-conversations/{TALK}/past.jsonl"));
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(5);
    let written = std::fs::File::options().append(true).open(past).unwrap();
    written.set_modified(later).unwrap();
    let steps = [
        (0, 0, true),
        (1, 60, false),
        (2, 120, true),
        (3, 180, false),
    ];
    given.work.guest().put_conversation(AgyTalk {
        id: TALK.into(),
        cwd: given.project.clone(),
        words: Some("One".into()),
        created_at: at(0),
        updated_at: at(180),
        told: vec![asked("One"), answered(1, "First.")],
        steps: steps
            .map(|(step, second, is_persons)| (step, at(second), is_persons))
            .into(),
        ..AgyTalk::default()
    });
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), ["One", "First."]);
    given.work.daemon.stop().await;
}

/// The app was there as the model was stopped in the midst of its words, of which `agy` tells
/// nothing again, also once somebody went on in a terminal.
#[tokio::test]
async fn what_was_said_until_a_stop_is_not_read_away() {
    let given = Given::new().await;
    given.says(TALK, &[("One", "First."), ("Two", "Second.")]);
    given.until_listed(1).await;
    given.open(TALK).await.unwrap();
    let folder = given.work.daemon.paths.instance_dir(given.work.id);
    let said = folder.join(format!("agy-conversations/{TALK}/said.jsonl"));
    let kept = std::fs::read_to_string(&said).unwrap();
    let mut last: Value = serde_json::from_str(kept.lines().last().unwrap()).unwrap();
    last["said"]["cut"] = json!({ "step": "step-3", "after": "step-1", "text": "Sec" });
    last["said"]["turn"]["reason"] = json!("stopped");
    std::fs::write(&said, format!("{kept}{last}\n")).unwrap();

    let tells = |more: &[(&str, &str)]| {
        let mut told = vec![asked("One"), answered(1, "First."), asked("Two")];
        let mut steps = vec![
            (0, at(0), true),
            (1, at(60), false),
            (2, at(120), true),
            (3, at(180), false),
        ];
        for (step, (message, answer)) in (4..).step_by(2).zip(more) {
            told.extend([asked(message), answered(step + 1, answer)]);
            steps.extend([
                (step, at(step * 60), true),
                (step + 1, at(step * 60 + 60), false),
            ]);
        }
        given.work.guest().put_conversation(AgyTalk {
            id: TALK.into(),
            cwd: given.project.clone(),
            words: Some("One".into()),
            created_at: at(0),
            updated_at: steps.last().unwrap().1,
            told,
            steps,
            ..AgyTalk::default()
        });
    };
    let mut expected = vec!["One", "First.", "Two", "Sec"];
    tells(&[]);
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), expected);
    expected.extend(["Three", "Third."]);
    tells(&[("Three", "Third.")]);
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), expected);
    stop(&given.work.window, given.work.id).await;
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), expected);
    given.work.daemon.stop().await;
}

/// Nobody can read it at once: that is said, and it is not tried over and over behind their back.
#[tokio::test]
async fn one_that_is_too_long_is_tried_once() {
    let given = Given::new().await;
    let long = AgyTalk {
        id: TALK.into(),
        cwd: given.project.clone(),
        words: Some("Fix the login page".into()),
        created_at: at(0),
        updated_at: at(600),
        is_too_long: true,
        ..AgyTalk::default()
    };
    given.work.guest().put_conversation(long);
    given.until_listed(1).await;
    eventually(|| async {
        given
            .work
            .daemon
            .paths
            .instance_dir(given.work.id)
            .join(format!("agy-conversations/{TALK}/too-long"))
            .exists()
    })
    .await;
    assert_eq!(given.times_read(), 1);
    for _ in 0..2 {
        let refused = given.open(TALK).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::ProviderFailed);
        assert_eq!(refused.param("reason"), Some("tooLong"));
    }
    // Another one is new, so that the list is read again.
    given.says(OTHER, &[("One", "First.")]);
    pass(2).await;
    given.until_listed(2).await;
    let kept = given.work.daemon.paths.instance_dir(given.work.id);
    let kept = kept.join(format!("agy-conversations/{OTHER}/past.jsonl"));
    eventually(|| async { kept.exists() }).await;
    assert_eq!(given.times_read(), 0);
    // Somebody went on with it, and it can be read now.
    given.says(TALK, &[("Fix the login page", "Done.")]);
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), ["Fix the login page", "Done."]);
    given.work.daemon.stop().await;
}

/// Gone in a terminal: what is kept here can still be read, and goes on no more.
#[tokio::test]
async fn one_that_agy_has_no_more_is_only_read() {
    let given = Given::new().await;
    given.says(TALK, &[("Fix the login page", "Done.")]);
    given.until_listed(1).await;
    given.open(TALK).await.unwrap();
    given.work.guest().drop_conversation(TALK);
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), ["Fix the login page", "Done."]);
    assert_eq!(shown.status.cannot_resume, Some(CannotResume::NoRecord));
    given.work.daemon.stop().await;
}

/// Reading it changes nothing for whoever types in the terminal.
#[tokio::test]
async fn one_that_a_terminal_has_open_can_be_looked_at() {
    let given = Given::new().await;
    given.says(TALK, &[("Fix the login page", "Done.")]);
    let open = AgyOpen {
        in_terminal: true,
        elsewhere: false,
    };
    given.work.guest().open_conversation(TALK, open);
    given.until_listed(1).await;
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), ["Fix the login page", "Done."]);
    given.work.daemon.stop().await;
}

#[tokio::test]
async fn a_long_answer_and_a_picture_are_read_whole() {
    let given = Given::new().await;
    let long = "word ".repeat(40_000);
    given.says(TALK, &[("Look at this", &long)]);
    given.until_listed(1).await;
    let shown = given.open(TALK).await.unwrap();
    let answer = shown
        .items
        .iter()
        .find(|item| matches!(item.body, ItemBody::Assistant { .. }))
        .unwrap();
    let (mut text, mut offset) = (String::new(), Some(0));
    while let Some(from) = offset {
        let asked = ItemTextQuery {
            chat: given.chat(TALK),
            item: answer.id.clone(),
            offset: from,
        };
        let page = given.work.window.call::<method::ChatItemText>(asked);
        let page = page.await.unwrap();
        text.push_str(&page.text);
        offset = page.next;
    }
    assert!(text == long, "{} of {} bytes", text.len(), long.len());

    // As the app keeps one that was sent in it.
    let account = given.work.daemon.paths.instance_dir(given.work.id);
    let copy = account.join("agy-conversations").join(TALK);
    let past = std::fs::read_to_string(copy.join("past.jsonl")).unwrap();
    let image = json!([{ "id": "img-1", "mediaType": "image/png", "bytes": 9 }]);
    let with_image = |line: &str| {
        let mut line: Value = serde_json::from_str(line).unwrap();
        let items = line.pointer_mut("/turn/items");
        let items = items.and_then(Value::as_array_mut);
        for item in items.into_iter().flatten() {
            if item["body"]["kind"] == "user" {
                item["body"]["images"] = image.clone();
            }
        }
        format!("{line}\n")
    };
    let past: String = past.lines().map(with_image).collect();
    std::fs::write(copy.join("past.jsonl"), past).unwrap();
    std::fs::create_dir_all(copy.join("images")).unwrap();
    std::fs::write(copy.join("images/img-1"), b"a picture").unwrap();
    let asked = |image: &str| {
        let asked = ChatImageQuery {
            chat: given.chat(TALK),
            image: image.into(),
            offset: 0,
        };
        given.work.window.call::<method::ChatImageGet>(asked)
    };
    let got = serde_json::to_value(asked("img-1").await.unwrap()).unwrap();
    assert_eq!(got["mediaType"], "image/png", "{got}");
    let missing = asked("img-2").await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::NotFound);
    given.work.daemon.stop().await;
}

/// Going back to a message, and going on from an answer: the copy has what was said before it,
/// with its times and pictures, and the other stays as it is.
#[tokio::test]
async fn a_copy_that_ends_before_a_message_has_all_that_was_before() {
    let given = Given::new().await;
    let turns = [("One", "First."), ("Two", "Second."), ("Three", "Third.")];
    given.says(TALK, &turns);
    given.until_listed(1).await;
    let shown = given.open(TALK).await.unwrap();
    let account = given.work.daemon.paths.instance_dir(given.work.id);
    let kept = account.join("agy-conversations");
    // The first message was sent in the app, with a picture.
    let said = std::fs::read_to_string(kept.join(TALK).join("said.jsonl")).unwrap();
    let mut lines: Vec<Value> = said
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let first = lines.iter_mut().find(|line| line.get("said").is_some());
    first.unwrap()["said"]["images"] =
        json!([{ "id": "img-1", "mediaType": "image/png", "bytes": 9 }]);
    let said: String = lines.iter().map(|line| format!("{line}\n")).collect();
    std::fs::write(kept.join(TALK).join("said.jsonl"), said).unwrap();
    std::fs::create_dir_all(kept.join(TALK).join("images")).unwrap();
    std::fs::write(kept.join(TALK).join("images/img-1"), b"a picture").unwrap();

    let third = shown
        .items
        .iter()
        .find(|item| words(std::slice::from_ref(*item)) == ["Three"])
        .unwrap();
    let data = given.work.daemon.paths.data_dir();
    let copying = testing::fork_agy(data, given.work.id, TALK, Some((3, &third.id)));
    let copy = copying.await.unwrap().unwrap();
    given.until_listed(2).await;
    let copied = given.open(&copy).await.unwrap();
    assert_eq!((&*copied.title, &copied.cwd), ("One", &given.project));
    assert_eq!((&*copied.title, &copied.cwd), ("One", &given.project));
    assert_eq!(words(&copied.items), ["One", "First.", "Two", "Second."]);
    let times = |shown: &ChatSnapshot| {
        let times = shown.items.iter().map(|item| (item.id.clone(), item.at));
        times.take(4).collect::<Vec<_>>()
    };
    assert_eq!(times(&copied), times(&shown));
    let ItemBody::User { images, .. } = &copied.items[0].body else {
        panic!("not a message: {:?}", copied.items[0]);
    };
    assert_eq!(images.len(), 1);
    let picture = kept.join(&copy).join("images/img-1");
    assert_eq!(std::fs::read(picture).unwrap(), b"a picture");
    let other = given.open(TALK).await.unwrap();
    assert_eq!(words(&other.items).len(), 6);

    let copying = testing::fork_agy(data, given.work.id, TALK, None);
    let whole = given.open(&copying.await.unwrap().unwrap()).await.unwrap();
    assert_eq!(words(&whole.items).len(), 6);

    let open = AgyOpen {
        in_terminal: true,
        elsewhere: false,
    };
    given.work.guest().open_conversation(TALK, open);
    let copying = testing::fork_agy(data, given.work.id, TALK, None);
    let refused = copying.await.unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::ConversationInUse);
    given.work.daemon.stop().await;
}

/// Somebody went back in a terminal, and on from there: the step before the message is another one
/// now, with the same number.
#[tokio::test]
async fn a_copy_is_not_made_of_what_nobody_here_has_seen() {
    let given = Given::new().await;
    let turns = [("One", "First."), ("Two", "Second."), ("Three", "Third.")];
    given.says(TALK, &turns);
    given.until_listed(1).await;
    let shown = given.open(TALK).await.unwrap();
    let mut items = shown.items.iter();
    let third = items.find(|item| words(std::slice::from_ref(*item)) == ["Three"]);
    let third = third.unwrap().id.clone();
    let data = given.work.daemon.paths.data_dir();
    let copy = async || {
        let copying = testing::fork_agy(data, given.work.id, TALK, Some((3, &third)));
        copying.await.unwrap()
    };
    copy().await.unwrap();
    let steps = [
        (0, 0, true),
        (1, 60, false),
        (2, 5_000, true),
        (3, 5_060, false),
    ];
    given.work.guest().put_conversation(AgyTalk {
        id: TALK.into(),
        cwd: given.project.clone(),
        words: Some("One".into()),
        created_at: at(0),
        updated_at: at(5_060),
        told: vec![
            asked("One"),
            answered(1, "First."),
            asked("Else"),
            answered(3, "Other."),
        ],
        steps: steps
            .map(|(step, second, is_persons)| (step, at(second), is_persons))
            .into(),
        ..AgyTalk::default()
    });
    let refused = copy().await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert_eq!(refused.param("reason"), Some("conversationChanged"));
    assert_eq!(given.work.guest().conversations().len(), 2);
    // Opened again it is shown as it is.
    let shown = given.open(TALK).await.unwrap();
    assert_eq!(words(&shown.items), ["One", "First.", "Else", "Other."]);
    given.work.daemon.stop().await;
}

/// Whoever asked for it gave up, or their window closed: nobody was told what the copy is called.
#[tokio::test]
async fn a_copy_that_nobody_waits_for_is_taken_back() {
    let given = Given::new().await;
    given.says(TALK, &[("One", "First.")]);
    given.until_listed(1).await;
    let guest = given.work.guest();
    guest.slow_copies(std::time::Duration::from_millis(300));
    let data = given.work.daemon.paths.data_dir();
    let copying = testing::fork_agy(data, given.work.id, TALK, None);
    let waited = tokio::time::timeout(std::time::Duration::from_millis(100), copying).await;
    assert!(waited.is_err());
    guest.take_asked();
    eventually(|| {
        let asked = guest.take_asked();
        let is_cleaned = asked.iter().any(|asked| asked.starts_with("clean "));
        async move { is_cleaned }
    })
    .await;
    assert_eq!(guest.conversations(), [TALK]);
    given.until_listed(1).await;

    // A page asks for half a minute, and says to nobody that it does no longer.
    guest.slow_copies(std::time::Duration::from_secs(40));
    let copying = testing::fork_agy(data, given.work.id, TALK, None);
    let a_minute = async {
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        pass(1).await;
    };
    let (refused, ()) = tokio::join!(copying, a_minute);
    assert_eq!(refused.unwrap().unwrap_err().code, ErrorCode::Busy);
    eventually(|| async { guest.conversations() == [TALK] }).await;
    given.until_listed(1).await;
    given.work.daemon.stop().await;
}

/// Asked for in a conversation that is open here: its program goes on, and the account's agy
/// makes the copy from where the message stands.
#[tokio::test]
async fn an_open_one_is_copied_from_where_a_message_stands() {
    let given = Given::new().await;
    given.says(TALK, &[("One", "First."), ("Two", "Second.")]);
    given.until_listed(1).await;
    given.open(TALK).await.unwrap();
    let wait = std::time::Duration::from_millis(100);
    let runners = script_chats(given.work.daemon.paths.data_dir(), wait, wait).unwrap();
    let new = NewChatHost {
        instance: given.work.id.to_string(),
        cwd: given.project.clone(),
        record: ChatRecord(json!({ "v": 1, "tab": "t1" })),
        provider: Some(AGY),
    };
    let window = &given.work.window;
    let host = window.call::<method::ChatHostCreate>(new).await.unwrap().id;
    let start = json!({
        "instance": given.chat(TALK).instance, "folder": given.project, "key": "start",
        "text": "", "host": host, "resume": { "session": TALK, "isFork": false },
    });
    let start = serde_json::from_value(start).unwrap();
    let started = window.call::<method::ChatStart>(start).await.unwrap();
    assert_eq!(started.chat, given.chat(TALK));
    let script = runners.conversation(&host).unwrap();
    script.lines(ready_and_hello());
    for (text, place) in [("One", "beginning"), ("Two", "step-1")] {
        let said = json!({ "kind": "user", "text": text, "origin": "composer", "images": 0 });
        let stands = json!({ "kind": "user_ref", "ref": place, "text": text });
        script.lines([said, stands].map(|event| json!({ "type": "event", "event": event })));
    }
    let ask = async |question: Value| {
        let asked = json!({ "chat": given.chat(TALK), "question": question });
        let asked = serde_json::from_value(asked).unwrap();
        let answer = given.work.window.call::<method::ChatAsk>(asked).await?;
        Ok::<_, ApiError>(serde_json::to_value(answer).unwrap()["replies"][0].take())
    };
    let copy = async |at: Option<&str>, mode: &str| {
        ask(json!({ "type": "copy_session", "id": TALK, "at": at, "mode": mode })).await
    };

    let before = copy(Some("step-1"), "before").await.unwrap();
    assert_eq!(before["type"], "session_copied", "{before}");
    assert_eq!(before["prompt"], "Two");
    let made = before["id"].as_str().unwrap();
    assert_ne!(made, TALK);
    let shown = given.open(made).await.unwrap();
    assert_eq!(words(&shown.items), ["One", "First."]);

    let first = copy(Some("beginning"), "before").await.unwrap();
    assert_eq!(
        (&first["id"], &first["prompt"]),
        (&Value::Null, &json!("One"))
    );
    let whole = copy(None, "all").await.unwrap();
    let shown = given.open(whole["id"].as_str().unwrap()).await.unwrap();
    assert_eq!(words(&shown.items), ["One", "First.", "Two", "Second."]);
    let nowhere = copy(Some("step-7"), "before").await.unwrap_err();
    assert_eq!(nowhere.code, ErrorCode::InvalidRequest);

    // All three are there for a new page of the folder to offer.
    given.until_listed(3).await;
    let listed = ask(json!({ "type": "list_sessions" })).await.unwrap();
    let listed = listed["sessions"].as_array().unwrap();
    assert_eq!(listed.len(), 3);
    assert!(listed.iter().all(|one| one["provider"] == "antigravity"));
    assert_eq!(script.sent("copy_session"), [Value::Null; 0]);
    given.work.daemon.stop().await;
}
