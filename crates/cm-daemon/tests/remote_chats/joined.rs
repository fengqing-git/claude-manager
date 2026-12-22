//! The computer and a phone on one conversation the phone started, as the app now takes it up:
//! the tab writes its record into the host the daemon made and watches the runner's
//! conversation, never a `claude` of its own (docs/daemon-chat/stage2.md, 一段對話一個程序).
//! Both send and answer, the first answer counts, and the computer types in the same terminal.
//! A prompt only the terminal can answer (Claude Code's own dialog, the plugin's hook passed
//! over) reaches the phone as needing the computer, and the computer answers it in that
//! terminal. A tab that closes gives the conversation back to the phone.

use bytes::Bytes;
use cm_client::{ChatWatch, HeldEvent, HeldSession};
use cm_proto::chat::ChatRef;
use cm_proto::{ChatRecord, UpdateChatHost, ViewerPlace, method};
use serde_json::{Value, json};

use crate::served::{eventually, has, next, until};
use crate::setup::{Computer, PhoneLink};
use crate::support::{commands_until, contains, event, file_until};

/// Claude Code's own permission dialog, as the terminal draws it.
const PERMISSION_DIALOG: &str = "\r\n Bash command\r\n\r\n   touch notes.txt\r\n\r\n \
    Do you want to proceed?\r\n \u{276f} 1. Yes\r\n   2. No, and tell Claude what to do \
    differently (esc)\r\n";

fn answer(chat: &Value, key: &str, card: &str, decision: &str) -> Value {
    json!({"chat": chat, "key": key, "action": {"kind": "answer", "card": card,
        "answer": {"kind": "permission", "decision": decision}}})
}

fn permission(id: &str, command: &str) -> Value {
    json!({"type": "permission", "id": id, "kind": "permission", "tool": "Bash",
        "input": {"command": command}, "canRemember": false})
}

fn is_card(event: &Value) -> bool {
    event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "card"
}

async fn next_card(phone: &mut PhoneLink, stream: u64) -> String {
    let seen = phone.until(stream, is_card).await;
    seen.last().unwrap()["item"]["id"]
        .as_str()
        .unwrap()
        .to_owned()
}

/// The phone starts a conversation and its `claude` says hello: its host and the conversation.
async fn phone_starts(computer: &Computer, phone: &mut PhoneLink) -> (String, ChatRef) {
    let accounts = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    let account = accounts["accounts"][0]["id"].clone();
    let folders = phone
        .call("folder.list", json!({"account": account}))
        .await
        .unwrap();
    let folder = folders["folders"][0]["id"].clone();
    let start = json!({"account": account, "folder": folder, "key": "p-start",
        "text": "start from the phone"});
    let started = phone.call("chat.start", start).await.unwrap();
    let host = started["host"].as_str().unwrap().to_owned();
    let chat: ChatRef = serde_json::from_value(started["chat"].clone()).unwrap();
    computer.served.hello(&host, 1, &chat.session).await;
    commands_until(&computer.served.run.bridge(&host), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    (host, chat)
}

/// What the app writes into the host as it takes the conversation up as a tab.
async fn take_up(computer: &Computer, host: &str, record: Value) {
    let hosts = computer.served.run.hosts().await;
    let held = hosts.iter().find(|listed| listed.id == host).unwrap();
    computer
        .served
        .app
        .call::<method::ChatHostUpdate>(UpdateChatHost {
            host: host.into(),
            record: ChatRecord(record),
            revision: held.revision,
        })
        .await
        .unwrap();
}

fn tab_record(chat: &ChatRef) -> Value {
    json!({"v": 1, "tab": {"id": "t-joined", "order": 0, "title": "project",
        "resume": chat.session}, "origin": "phone"})
}

/// The tab's view of the conversation and of its terminal.
async fn join(computer: &Computer, host: &str, chat: &ChatRef) -> (ChatWatch, HeldSession) {
    take_up(computer, host, tab_record(chat)).await;
    let mut tab = computer.served.watch(chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    let pane = computer.served.run.terminal(host).await;
    (tab, pane)
}

async fn shown_until(pane: &mut HeldSession, wanted: &str) {
    let mut shown = Vec::new();
    while !contains(&shown, wanted.as_bytes()) {
        match tokio::time::timeout(crate::support::WAIT, pane.next_event()).await {
            Ok(Some(HeldEvent::Stdout(bytes))) => shown.extend_from_slice(&bytes),
            Ok(Some(_)) => {}
            other => panic!("{wanted:?} never showed: {other:?}"),
        }
    }
}

fn no_second_claude(computer: &Computer) {
    assert!(
        !computer.served.run.ctl_file("claude-2.args").exists(),
        "one `claude` all along"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_computer_joins_a_conversation_the_phone_started_and_both_work_on_it() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (host, chat) = phone_starts(&computer, &mut phone).await;
    let wire = serde_json::to_value(&chat).unwrap();
    let opened = phone
        .call("chat.open", json!({"chat": wire}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();
    let (mut tab, pane) = join(&computer, &host, &chat).await;

    // A card: both see it; the computer answers first, and the phone hears so.
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": chat.session})),
            permission("p1", "touch notes.txt"),
        ],
    );
    let card = next_card(&mut phone, stream).await;
    until(&mut tab, |item| has(item, is_card)).await;
    let allow = json!({"kind": "answer", "card": card,
        "answer": {"kind": "permission", "decision": "allow"}});
    computer
        .served
        .command(&chat, "d-a1", allow, Some(tab.viewer()))
        .await
        .unwrap();
    let late = phone
        .call("chat.command", answer(&wire, "p-a1", &card, "allow"))
        .await
        .unwrap();
    assert_eq!(late["outcome"], "alreadyAnswered");
    assert_eq!(late["item"]["body"]["state"]["viewer"]["id"], "main:tab");

    // The next one the phone answers first, and the computer's tab sees who did.
    computer.served.run.say(&host, &[permission("p2", "ls")]);
    let second = next_card(&mut phone, stream).await;
    let answered = phone
        .call("chat.command", answer(&wire, "p-a2", &second, "deny"))
        .await
        .unwrap();
    assert_eq!(answered["outcome"], "done");
    let by_phone = format!("phone-{}", phone.id);
    until(&mut tab, |item| {
        has(item, |event| {
            event["kind"] == "itemChanged"
                && event["item"]["body"]["state"]["viewer"]["id"] == by_phone.as_str()
        })
    })
    .await;

    // In its terminal, the computer types to the same `claude`.
    pane.control()
        .send_input(Bytes::from_static(b"typed at the computer"))
        .await
        .unwrap();
    file_until(&computer.served.run.ctl_file("claude-1.input"), |bytes| {
        contains(bytes, b"typed at the computer")
    })
    .await;
    no_second_claude(&computer);

    // The tab closes and gives the conversation back: the phone goes on with it.
    drop(pane);
    drop(tab);
    take_up(&computer, &host, json!({"madeFor": "phone"})).await;
    computer.served.run.say(
        &host,
        &[event(
            json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""}),
        )],
    );
    phone
        .until(stream, |event| {
            event["kind"] == "statusChanged" && event["status"]["state"] == "idle"
        })
        .await;
    let send =
        json!({"chat": wire, "key": "p-send", "action": {"kind": "send", "text": "still here"}});
    let sent = phone.call("chat.command", send).await.unwrap();
    assert_eq!(sent["outcome"], "done");
    commands_until(&computer.served.run.bridge(&host), |command| {
        command["type"] == "fill_prompt" && command["text"] == "still here "
    })
    .await;

    // Given back, it is the service's own again: its host goes once its `claude` ended and the
    // phone, the last to watch, is gone.
    let device = phone.phone.device;
    phone.relay.presence(device, false).await;
    std::fs::write(computer.served.run.ctl_file("claude-1.exit"), "0").unwrap();
    eventually(|| async {
        !computer
            .served
            .run
            .hosts()
            .await
            .iter()
            .any(|listed| listed.id == host)
    })
    .await;
    no_second_claude(&computer);
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_prompt_only_the_terminal_can_answer_is_answered_at_the_computer() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (host, chat) = phone_starts(&computer, &mut phone).await;
    let wire = serde_json::to_value(&chat).unwrap();
    let opened = phone
        .call("chat.open", json!({"chat": wire}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();

    // Claude Code shows its own permission dialog, and the plugin's hook was passed over (a
    // plugin above sent the request past it): no card, only the terminal can answer.
    computer.served.run.screen(1, "dialog", PERMISSION_DIALOG);
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": chat.session})),
            event(
                json!({"kind": "tool_start", "id": "toolu_1", "tool": "Bash",
                "input": {"command": "touch notes.txt"}, "agent": null}),
            ),
            event(json!({"kind": "attention", "reason": "permission",
                "message": "Claude needs your permission to use Bash", "skipped": true})),
        ],
    );
    let seen = phone
        .until(stream, |event| {
            event["kind"] == "statusChanged" && event["status"]["need"]["kind"] == "terminal"
        })
        .await;
    let status = &seen.last().unwrap()["status"];
    assert_eq!(status["need"]["reason"], "permission", "{status}");
    assert_eq!(status["state"], "needsApproval", "{status}");
    assert!(!seen.iter().any(is_card), "no card to answer away");

    // The computer opens the conversation, sees that dialog in its terminal and answers it there.
    let (_tab, mut pane) = join(&computer, &host, &chat).await;
    shown_until(&mut pane, "Do you want to proceed?").await;
    pane.control()
        .send_input(Bytes::from_static(b"1"))
        .await
        .unwrap();
    file_until(&computer.served.run.ctl_file("claude-1.input"), |bytes| {
        bytes.ends_with(b"1")
    })
    .await;
    computer.served.run.say(
        &host,
        &[
            event(
                json!({"kind": "tool_end", "id": "toolu_1", "isError": false, "text": "",
                "agent": null, "task": null, "worktree": null}),
            ),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    let after = phone
        .until(stream, |event| {
            event["kind"] == "statusChanged" && event["status"]["state"] == "idle"
        })
        .await;
    assert!(
        after.last().unwrap()["status"].get("need").is_none(),
        "{after:?}"
    );
    no_second_claude(&computer);
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_dialog_before_claude_code_is_ready_is_answered_at_the_computer() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let accounts = phone
        .call("computer.get", json!({"chat": {"protocol": 1}}))
        .await
        .unwrap();
    let account = accounts["accounts"][0]["id"].clone();
    let folders = phone
        .call("folder.list", json!({"account": account}))
        .await
        .unwrap();
    let folder = folders["folders"][0]["id"].clone();
    let start = json!({"account": account, "folder": folder, "key": "p-start",
        "text": "start from the phone"});
    let started = phone.call("chat.start", start).await.unwrap();
    let host = started["host"].as_str().unwrap().to_owned();
    let chat: ChatRef = serde_json::from_value(started["chat"].clone()).unwrap();

    // Claude Code stops at a dialog of its own before its plugin can say a word: the first
    // message waits, and nothing reaches the bridge.
    file_until(&computer.served.run.ctl_file("claude-1.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;
    computer.served.run.screen(
        1,
        "trust",
        "\r\n Do you trust the files in this folder?\r\n \u{276f} 1. Yes, proceed\r\n   2. No, exit\r\n",
    );
    let (_tab, mut pane) = join(&computer, &host, &chat).await;
    shown_until(&mut pane, "Do you trust the files in this folder?").await;
    let commands = computer.served.run.bridge(&host).join("commands.jsonl");
    assert!(
        std::fs::read_to_string(&commands)
            .unwrap_or_default()
            .lines()
            .all(|line| !line.contains("fill_prompt")),
        "the first message waits for Claude Code"
    );

    // The computer answers it in the terminal; once Claude Code is ready, the message goes.
    pane.control()
        .send_input(Bytes::from_static(b"\r"))
        .await
        .unwrap();
    computer.served.hello(&host, 1, &chat.session).await;
    commands_until(&computer.served.run.bridge(&host), |command| {
        command["type"] == "fill_prompt" && command["text"] == "start from the phone "
    })
    .await;
    no_second_claude(&computer);
    computer.served.stop().await;
}
