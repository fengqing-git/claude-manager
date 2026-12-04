//! The whole way through the chat service: `chat.hello` grants the app the terminal, `chat.start`
//! runs the daemon's own runner (the bridge's `init`, `claude`'s arguments, what is typed into
//! the terminal), a window watching gets a snapshot then every event in order, two windows see
//! one card and the first answer counts, and an image added goes to Linux with its message.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::ChatWatchItem;
use cm_proto::chat::{
    AddChatImage, ChatCommandResult, ChatListQuery, ChatOpened, ConversationState,
};
use cm_proto::{ViewerPlace, method};
use serde_json::{Value, json};

use crate::served::{Served, events, has, next, until};
use crate::support::{commands_until, contains, event, file_until};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01";

fn is_added(kind: &'static str) -> impl Fn(&Value) -> bool {
    move |event| event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == kind
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_runs_on_the_daemons_runner_from_its_start_to_its_first_turn() {
    let served = Served::start().await;
    let hello = json!({"protocol": 1, "capabilities": ["images", "queue", "terminal"]});
    let answer = served
        .app
        .call::<method::ChatGreet>(serde_json::from_value(hello).unwrap())
        .await
        .unwrap();
    assert!(
        answer
            .capabilities
            .contains(&cm_proto::chat::Capability::Terminal),
        "{answer:?}"
    );

    let (host, started) = served
        .start_chat(json!({"mode": "plan", "model": "opus"}))
        .await;
    let session = started.chat.session.clone();
    assert!(
        cm_proto::chat::is_session_id(&session),
        "an id of the daemon's"
    );
    let mut tab = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a new viewer gets a snapshot");
    };
    assert_eq!(snapshot.chat, started.chat);

    let bridge = served.run.bridge(&host);
    let init = file_until(&bridge.join("init.json"), |bytes| bytes.ends_with(b"\n")).await;
    let init: Value = serde_json::from_slice(&init).unwrap();
    assert_eq!(init["claim"], session.as_str());
    let args = file_until(&served.run.ctl_file("claude-1.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;
    let args: Vec<String> = serde_json::from_slice(&args).unwrap();
    let after = |flag: &str| {
        args.iter()
            .position(|arg| arg == flag)
            .map(|at| args[at + 1].clone())
    };
    assert_eq!(after("--session-id"), Some(session.clone()));
    assert_eq!(after("--permission-mode").as_deref(), Some("plan"));
    assert_eq!(after("--model").as_deref(), Some("opus"));

    served.hello(&host, 1, &session).await;
    let commands = commands_until(&bridge, |command| command["type"] == "view").await;
    assert_eq!(commands[0]["view"], "chat", "cards stay in the chat");
    let input = served.run.ctl_file("claude-1.input");
    file_until(&input, |bytes| bytes.ends_with(b"\r\x1b")).await;
    let send = json!({"kind": "send", "text": "hello there"});
    let sent = served
        .command(&started.chat, "k1", send, Some("main:tab"))
        .await
        .unwrap();
    assert_eq!(sent, ChatCommandResult::Done);
    let commands = commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    assert_eq!(commands.last().unwrap()["text"], "hello there ");
    file_until(&input, |bytes| contains(bytes, b"\x1b\r")).await;

    served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": session})),
            event(
                json!({"kind": "user", "text": "hello there", "origin": "composer", "images": 0}),
            ),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "Hi!"})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    let items = until(&mut tab, |item| has(item, is_added("turnEnd"))).await;
    let seqs: Vec<u64> = events(&items).iter().map(|event| event.seq).collect();
    let first = snapshot.next;
    assert_eq!(
        seqs,
        (first..first + seqs.len() as u64).collect::<Vec<_>>(),
        "in order, without a gap"
    );
    let words: Vec<Value> = events(&items)
        .iter()
        .map(|event| serde_json::to_value(&event.body).unwrap())
        .collect();
    assert!(
        words
            .iter()
            .any(|event| is_added("user")(event) && event["item"]["body"]["text"] == "hello there")
    );
    assert!(words.iter().any(|event| event.to_string().contains("Hi!")));

    // The list knows it; `chat.seen` tells every viewer at once.
    let page = served
        .app
        .call::<method::ChatList>(ChatListQuery::default())
        .await
        .unwrap();
    let listed = page.live.iter().find(|entry| entry.chat == started.chat);
    assert!(listed.is_some_and(|entry| entry.state == ConversationState::Idle && entry.is_unseen));
    let is_unseen =
        |event: &Value| event["kind"] == "statusChanged" && event["status"]["isUnseen"] == true;
    if !items.iter().any(|item| has(item, is_unseen)) {
        until(&mut tab, |item| has(item, is_unseen)).await;
    }
    let seen = json!({"chat": started.chat});
    served
        .app
        .call::<method::ChatSeen>(serde_json::from_value(seen).unwrap())
        .await
        .unwrap();
    until(&mut tab, |item| {
        has(item, |event| {
            event["kind"] == "statusChanged" && event["status"].get("isUnseen").is_none()
        })
    })
    .await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_windows_see_one_card_and_the_first_answer_counts() {
    let served = Served::start().await;
    let (host, started) = served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    let mut main = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    let mut other = served.watch(&started.chat, "other", ViewerPlace::Tab).await;
    next(&mut main).await;
    next(&mut other).await;
    served.hello(&host, 1, &session).await;
    served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": session})),
            json!({"type": "permission", "id": "p1", "kind": "permission", "tool": "Bash",
                "input": {"command": "ls"}, "canRemember": false}),
        ],
    );
    let items = until(&mut main, |item| has(item, is_added("card"))).await;
    let card = events(&items)
        .into_iter()
        .map(|event| serde_json::to_value(&event.body).unwrap())
        .find(|event| is_added("card")(event))
        .unwrap()["item"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    until(&mut other, |item| has(item, is_added("card"))).await;

    let answer = |decision: &str| {
        json!({"kind": "answer", "card": card,
            "answer": {"kind": "permission", "decision": decision}})
    };
    let first = served
        .command(&started.chat, "a1", answer("allow"), Some(main.viewer()))
        .await
        .unwrap();
    assert_eq!(first, ChatCommandResult::Done);
    let second = served
        .command(&started.chat, "a2", answer("deny"), Some(other.viewer()))
        .await
        .unwrap();
    assert!(
        matches!(second, ChatCommandResult::AlreadyAnswered { .. }),
        "{second:?}"
    );
    let commands = commands_until(&served.run.bridge(&host), |command| {
        command["type"] == "answer"
    })
    .await;
    let answers: Vec<&Value> = commands
        .iter()
        .filter(|command| command["type"] == "answer")
        .collect();
    assert_eq!(answers.len(), 1, "the bridge hears one answer");
    assert_eq!(answers[0]["decision"], "allow");
    let main_id = main.viewer().to_owned();
    let is_answered = move |event: &Value| {
        event["kind"] == "itemChanged"
            && event["item"]["body"]["state"]["state"] == "answered"
            && event["item"]["body"]["state"]["viewer"]["id"] == main_id.as_str()
    };
    until(&mut other, |item| has(item, &is_answered)).await;
    until(&mut main, |item| has(item, &is_answered)).await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_image_added_goes_to_linux_with_its_message() {
    let served = Served::start().await;
    let (host, started) = served.start_chat(json!({})).await;
    let session = started.chat.session.clone();
    served.hello(&host, 1, &session).await;
    let added = served
        .app
        .call::<method::ChatAddImage>(AddChatImage {
            instance: started.chat.instance,
            data: STANDARD.encode(PNG),
            upload: None,
            offset: None,
            total: None,
        })
        .await
        .unwrap();
    let send = json!({"kind": "send", "text": "what is this", "images": [added.id]});
    served
        .command(&started.chat, "i1", send, None)
        .await
        .unwrap();
    let commands = commands_until(&served.run.bridge(&host), |command| {
        command["type"] == "image"
    })
    .await;
    let saved = commands.last().unwrap();
    assert_eq!(saved["id"], added.id.as_str());
    assert_eq!(
        STANDARD.decode(saved["data"].as_str().unwrap()).unwrap(),
        PNG
    );
    let path = format!("\x1b[200~/fake/images/{}.png\x1b[201~", added.id);
    file_until(&served.run.ctl_file("claude-1.input"), |bytes| {
        contains(bytes, path.as_bytes())
    })
    .await;
    served.stop().await;
}
