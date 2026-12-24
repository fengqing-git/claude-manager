//! A conversation whose runner or programs end under it is rebuilt by the chat service by
//! itself (stage2.md, 執行者當掉後的重建): its runner panicking or stopping by itself, its bridge
//! or its `claude` killed. The viewer's stream goes on with the rebuilt runner's snapshot and
//! never sees the conversation end; `claude` starts again in the same session with the queue,
//! images and all; a key the first runner took is not carried out twice; other conversations go
//! on untouched. The engine's own end is not rebuilt, and past the limit the conversation stops
//! ended, its host with it, until [繼續] takes it up again.

use std::time::Duration;

use cm_client::ChatWatchItem;
use cm_daemon::testing::{ChatFault, RebuildTiming};
use cm_proto::chat::{ChatCommandResult, ChatOpened, ConversationState};
use cm_proto::{
    ChatHostState, ChatRecoveryCause, ChatRecoveryState, SendState, ViewerPlace, method,
};
use serde_json::{Value, json};

use crate::recovery_support::{
    QUICK, add_image, fills, hello_again, host_of, is_ended, is_listed, notices, queue_after,
    queue_keys, rebuilt, running, send, send_state, start_turn, until_recovery,
};
use crate::served::{Served, events, eventually, has, next, until};
use crate::support::{SESSION, commands_until, contains, event, file_until, parse_lines};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_runner_that_panics_is_rebuilt_with_its_queue_and_its_viewer_goes_on() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    start_turn(&served, &mut running).await;
    let image = add_image(&served, &chat).await;
    let queued = [
        send(&served, &chat, "k0", "first, later", &[]).await,
        send(&served, &chat, "k1", "then this", &[image]).await,
    ];
    assert_eq!(
        queued,
        [1, 2].map(|position| ChatCommandResult::Queued { position })
    );
    let folder = served
        .run
        .daemon
        .paths
        .data_dir()
        .join("chats")
        .join(&running.host);
    file_until(&folder.join("conversation.json"), |bytes| {
        contains(bytes, b"\"k1\"")
    })
    .await;

    cm_daemon::testing::break_chat(served.run.daemon.paths.data_dir(), &chat, ChatFault::Panic)
        .await
        .unwrap()
        .unwrap();
    let (_, snapshot) = rebuilt(&mut running.tab, &running.epoch).await;
    assert_eq!(snapshot.chat, chat, "the same conversation");
    queue_after(&mut running.tab, &snapshot, &["k0", "k1"]).await;
    until_recovery(
        &served,
        &running.host,
        ChatRecoveryState::Rebuilding,
        ChatRecoveryCause::RunnerFailed,
    )
    .await;
    assert!(is_listed(&served, &chat).await, "still live while rebuilt");
    assert_eq!(
        std::fs::read_dir(folder.join("images")).unwrap().count(),
        1,
        "the waiting image stayed with its message"
    );

    // A key the runner that panicked took is answered as it was, and not queued again.
    let again = send(&served, &chat, "k0", "first, later", &[]).await;
    assert_eq!(again, ChatCommandResult::Queued { position: 1 });

    // Once `claude` is back the queue goes in, in order, each message once.
    hello_again(&served, &running.host, 2, 2).await;
    commands_until(&served.run.bridge(&running.host), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    assert_eq!(fills(&served, &running.host, "first, later "), 1);
    let kept: Value =
        serde_json::from_slice(&std::fs::read(folder.join("conversation.json")).unwrap()).unwrap();
    assert!(kept.get("endedBy").is_none(), "it never ended: {kept}");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_runner_that_stops_by_itself_is_rebuilt() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    let stop = json!({"kind": "stop"});
    served.command(&chat, "k0", stop, None).await.unwrap();
    cm_daemon::testing::break_chat(served.run.daemon.paths.data_dir(), &chat, ChatFault::Stop)
        .await
        .unwrap()
        .unwrap();
    let (_, snapshot) = rebuilt(&mut running.tab, &running.epoch).await;
    assert_eq!(snapshot.chat, chat);
    // What the runner before took is known to have gone; of any other key this log can only say
    // that it is another than it went to.
    for (key, state) in [("k0", SendState::Taken), ("k9", SendState::Unknown)] {
        let told = send_state(&served, &chat, key).await;
        assert_eq!((told.state, &told.epoch), (state, &snapshot.epoch), "{key}");
    }
    until_recovery(
        &served,
        &running.host,
        ChatRecoveryState::Rebuilding,
        ChatRecoveryCause::RunnerFailed,
    )
    .await;
    hello_again(&served, &running.host, 2, 2).await;
    assert_eq!(
        host_of(&served, &running.host).await.state,
        ChatHostState::Live,
        "the host lived on"
    );
    let done = send(&served, &chat, "k1", "after it", &[]).await;
    assert_eq!(done, ChatCommandResult::Done);
    commands_until(&served.run.bridge(&running.host), |command| {
        command["type"] == "fill_prompt" && command["text"] == "after it "
    })
    .await;
    served.stop().await;
}

/// From another window or a phone, while the one that sent it was away.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_taken_back_went_nowhere_after_a_rebuild_and_a_restart_too() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    start_turn(&served, &mut running).await;
    for key in ["k0", "k1"] {
        send(&served, &chat, key, "later", &[]).await;
    }
    let back = json!({"kind": "unqueue", "entry": "k0"});
    served.command(&chat, "u0", back, None).await.unwrap();

    cm_daemon::testing::break_chat(served.run.daemon.paths.data_dir(), &chat, ChatFault::Panic)
        .await
        .unwrap()
        .unwrap();
    let (_, snapshot) = rebuilt(&mut running.tab, &running.epoch).await;
    for (key, state) in [("k0", SendState::Withdrawn), ("k1", SendState::Waiting)] {
        let told = send_state(&served, &chat, key).await;
        assert_eq!((told.state, &told.epoch), (state, &snapshot.epoch), "{key}");
    }

    // [繼續] in a new tab: sent again under its key, it goes nowhere there either.
    let served = served.restart().await;
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (_, again) = served.start_chat(resume).await;
    send(&served, &again.chat, "k0", "later", &[]).await;
    let told = send_state(&served, &again.chat, "k0").await;
    assert_eq!(told.state, SendState::Withdrawn);
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bridge_that_is_killed_is_rebuilt_and_its_claude_started_again() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    let image = add_image(&served, &chat).await;

    std::fs::write(served.run.bridge(&running.host).join("kill"), "").unwrap();
    let (_, snapshot) = rebuilt(&mut running.tab, &running.epoch).await;
    assert_eq!(snapshot.chat, chat);
    assert_eq!(notices(&snapshot), [""; 0], "no turn was cut off");
    until_recovery(
        &served,
        &running.host,
        ChatRecoveryState::Rebuilding,
        ChatRecoveryCause::BridgeEnded,
    )
    .await;
    hello_again(&served, &running.host, 2, 2).await;
    let programs = std::fs::read(served.run.bridge(&running.host).join("program.json")).unwrap();
    assert_eq!(
        programs
            .split(|byte| *byte == b'\n')
            .filter(|line| !line.is_empty())
            .count(),
        2
    );

    // An image added before the bridge went still goes to Linux with its message.
    let done = send(&served, &chat, "k1", "look", &[image]).await;
    assert_eq!(done, ChatCommandResult::Done);
    commands_until(&served.run.bridge(&running.host), |command| {
        command["type"] == "image"
    })
    .await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_going_in_when_its_claude_is_killed_goes_in_again() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    let done = send(&served, &chat, "k1", "on its way", &[]).await;
    assert_eq!(done, ChatCommandResult::Done);
    // The plugin has not said that its words are in: Enter was not pressed.
    commands_until(&served.run.bridge(&running.host), |command| {
        command["type"] == "fill_prompt"
    })
    .await;

    std::fs::write(served.run.ctl_file("claude-1.kill"), "").unwrap();
    let (_, snapshot) = rebuilt(&mut running.tab, &running.epoch).await;
    queue_after(&mut running.tab, &snapshot, &["k1"]).await;
    hello_again(&served, &running.host, 2, 2).await;
    eventually(|| async { fills(&served, &running.host, "on its way ") == 2 }).await;
    served.stop().await;
}

/// The person's own hooks may run for seconds before Claude Code writes a message down.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_entered_when_its_claude_is_killed_waits_for_the_person_with_its_picture() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    let host = running.host.clone();
    let image = add_image(&served, &chat).await;
    let done = send(&served, &chat, "k1", "look", &[image]).await;
    assert_eq!(done, ChatCommandResult::Done);
    let bridge = served.run.bridge(&host);
    let is_fill = |command: &Value| command["type"] == "fill_prompt";
    let commands = commands_until(&bridge, is_fill).await;
    let fill = commands.iter().find(|command| is_fill(command)).unwrap();
    let filled = json!({"kind": "prompt_filled", "requestId": fill["requestId"],
        "isFilled": true, "refusal": null});
    served.run.say(&host, &[event(filled)]);
    file_until(&served.run.ctl_file("claude-1.input"), |bytes| {
        bytes.ends_with(b"\r")
    })
    .await;
    let told =
        json!({"kind": "user", "text": "[Image #1] look", "origin": "composer", "images": 1});
    served.run.say(&host, &[event(told)]);
    until(&mut running.tab, |item| {
        has(item, |event| {
            event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "user"
        })
    })
    .await;

    std::fs::write(served.run.ctl_file("claude-1.kill"), "").unwrap();
    let (_, snapshot) = rebuilt(&mut running.tab, &running.epoch).await;
    queue_after(&mut running.tab, &snapshot, &["k1"]).await;
    hello_again(&served, &host, 2, 2).await;
    let mut tab = served.watch(&chat, "second", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a snapshot");
    };
    assert_eq!(snapshot.queue.len(), 1, "it did not go by itself");
    assert!(snapshot.queue[0].is_failed, "it says that it was not sent");

    let retry = json!({"kind": "retry"});
    served.command(&chat, "r1", retry, None).await.unwrap();
    let sent = |bytes: &[u8]| -> Vec<Value> {
        let commands = parse_lines(bytes).into_iter();
        commands
            .filter(|command| command["type"] == "image")
            .collect()
    };
    let file = bridge.join("commands.jsonl");
    let images = sent(&file_until(&file, |bytes| sent(bytes).len() == 2).await);
    assert_eq!(images[1]["data"], images[0]["data"], "the picture is whole");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_message_sent_again_under_its_key_is_answered_as_it_was_and_keeps_its_picture() {
    let served = Served::start().await;
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    start_turn(&served, &mut running).await;
    let image = add_image(&served, &chat).await;
    let folder = served
        .run
        .daemon
        .paths
        .data_dir()
        .join("chats")
        .join(&running.host);
    // The first answer was lost on its way: the same picture again, then the same one anew.
    for images in [[image.clone()], [image], [add_image(&served, &chat).await]] {
        let queued = send(&served, &chat, "k1", "look", &images).await;
        assert_eq!(queued, ChatCommandResult::Queued { position: 1 });
    }
    send(&served, &chat, "k2", "and this", &[]).await;
    let kept = file_until(&folder.join("conversation.json"), |bytes| {
        contains(bytes, b"\"k2\"")
    })
    .await;
    let kept: Value = serde_json::from_slice(&kept).unwrap();
    assert_eq!(queue_keys(&kept["queue"]), ["k1", "k2"]);
    assert_eq!(kept["queue"][0]["images"].as_array().map(Vec::len), Some(1));
    assert_eq!(
        std::fs::read_dir(folder.join("images")).unwrap().count(),
        1,
        "the picture is kept once"
    );

    // Under a key of its own, a message names pictures that are still there.
    let gone = json!({"kind": "send", "text": "look", "images": ["img-gone"]});
    let refused = served.command(&chat, "k3", gone, None).await.unwrap_err();
    assert!(refused.message.contains("attach it again"), "{refused:?}");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claude_that_is_killed_is_rebuilt_and_its_waiting_card_goes() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    served.run.say(
        &running.host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            json!({"type": "permission", "id": "p1", "kind": "permission", "tool": "Bash",
                "input": {"command": "ls"}, "canRemember": false}),
        ],
    );
    until(&mut running.tab, |item| {
        has(item, |event| {
            event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "card"
        })
    })
    .await;

    std::fs::write(served.run.ctl_file("claude-1.kill"), "").unwrap();
    let (_, snapshot) = rebuilt(&mut running.tab, &running.epoch).await;
    // The `claude` that asked is gone, and the new one never asked: no card waits.
    assert!(
        !serde_json::to_string(&snapshot.items)
            .unwrap()
            .contains("\"pending\""),
        "{:?}",
        snapshot.items
    );
    assert_ne!(snapshot.status.state, ConversationState::NeedsApproval);
    assert_eq!(notices(&snapshot), ["turn_interrupted"]);
    until_recovery(
        &served,
        &running.host,
        ChatRecoveryState::Rebuilding,
        ChatRecoveryCause::ClaudeEnded,
    )
    .await;
    hello_again(&served, &running.host, 2, 2).await;
    assert!(is_listed(&served, &chat).await);
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_engine_that_cannot_go_on_ends_the_conversation_and_is_not_rebuilt() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    start_turn(&served, &mut running).await;
    assert_eq!(
        send(&served, &chat, "k0", "kept", &[]).await,
        ChatCommandResult::Queued { position: 1 }
    );

    served.run.say(
        &running.host,
        &[json!({"type": "failed", "reason": "the plugin could not load"})],
    );
    let items = until(&mut running.tab, |item| has(item, is_ended)).await;
    let ended = events(&items)
        .into_iter()
        .map(|event| serde_json::to_value(&event.body).unwrap())
        .find(is_ended)
        .unwrap();
    assert_eq!(ended["reason"], "failed");
    let folder = served
        .run
        .daemon
        .paths
        .data_dir()
        .join("chats")
        .join(&running.host);
    let kept = file_until(&folder.join("conversation.json"), |bytes| {
        contains(bytes, br#""endedBy":"failed""#)
    })
    .await;
    let kept: Value = serde_json::from_slice(&kept).unwrap();
    assert_eq!(
        queue_keys(&kept["queue"]),
        ["k0"],
        "its queue is kept for [繼續]"
    );
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(
        !served.run.ctl_file("claude-2.args").exists(),
        "nothing is started again"
    );
    assert_eq!(host_of(&served, &running.host).await.recovery, None);
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn breaking_too_often_stops_it_ended_until_it_is_continued() {
    let served = Served::start().await;
    served.rebuild_within(RebuildTiming {
        max_rebuilds: 2,
        ..QUICK
    });
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    for run in 1..=2 {
        std::fs::write(served.run.ctl_file(&format!("claude-{run}.kill")), "").unwrap();
        let (_, snapshot) = rebuilt(&mut running.tab, &running.epoch).await;
        running.epoch = snapshot.epoch.clone();
        let count = usize::try_from(run).unwrap() + 1;
        hello_again(&served, &running.host, run + 1, count).await;
    }
    start_turn(&served, &mut running).await;
    assert_eq!(
        send(&served, &chat, "k0", "for later", &[]).await,
        ChatCommandResult::Queued { position: 1 }
    );

    // A third break in a row: the conversation ends, and the host after it.
    std::fs::write(served.run.ctl_file("claude-3.kill"), "").unwrap();
    let items = until(&mut running.tab, |item| has(item, is_ended)).await;
    assert!(
        !items
            .iter()
            .any(|item| matches!(item, ChatWatchItem::Opened(_))),
        "not rebuilt again"
    );
    let host = &running.host;
    until_recovery(
        &served,
        host,
        ChatRecoveryState::Stopped,
        ChatRecoveryCause::ClaudeEnded,
    )
    .await;
    eventually(|| async {
        matches!(
            host_of(&served, host).await.state,
            ChatHostState::Ended { .. }
        )
    })
    .await;
    assert_eq!(host_of(&served, host).await.recovery.unwrap().attempt, 2);
    assert!(!served.run.ctl_file("claude-4.args").exists());

    // [繼續] in a new tab takes the session up, its queue with it, and says where it stopped.
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (_, again) = served.start_chat(resume).await;
    assert_eq!(again.chat, chat);
    let mut tab = served.watch(&again.chat, "main", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a snapshot");
    };
    assert_eq!(notices(&snapshot), ["turn_interrupted"]);
    queue_after(&mut tab, &snapshot, &["k0"]).await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_conversation_breaking_leaves_the_others_alone() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut broken = running(&served, 1).await;
    let other_session = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let (other_host, started) = served
        .start_chat(json!({"resume": {"session": other_session, "isFork": false}}))
        .await;
    served.hello(&other_host, 2, other_session).await;
    let mut other = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(first)) = next(&mut other).await else {
        panic!("a snapshot");
    };

    cm_daemon::testing::break_chat(
        served.run.daemon.paths.data_dir(),
        &broken.chat,
        ChatFault::Panic,
    )
    .await
    .unwrap()
    .unwrap();
    served.run.say(
        &other_host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": other_session})),
            event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "unbothered"})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    let items = until(&mut other, |item| {
        has(item, |event| {
            event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "turnEnd"
        })
    })
    .await;
    assert!(
        !items
            .iter()
            .any(|item| matches!(item, ChatWatchItem::Opened(_))),
        "the other conversation's log goes on as it was"
    );
    let seqs: Vec<u64> = events(&items).iter().map(|event| event.seq).collect();
    assert_eq!(
        seqs,
        (first.next..first.next + seqs.len() as u64).collect::<Vec<_>>()
    );
    rebuilt(&mut broken.tab, &broken.epoch).await;
    hello_again(&served, &broken.host, 3, 2).await;
    assert!(host_of(&served, &other_host).await.recovery.is_none());
    assert!(
        !served.run.ctl_file("claude-4.args").exists(),
        "the other kept its claude"
    );
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_claude_its_window_closed_is_not_rebuilt_and_its_bridge_still_removes_the_worktree() {
    let served = Served::start().await;
    served.rebuild_within(QUICK);
    let mut running = running(&served, 1).await;
    let chat = running.chat.clone();
    let pane = served.run.terminal(&running.host).await;
    pane.control().close().await.unwrap();
    let items = until(&mut running.tab, |item| has(item, is_ended)).await;
    let ended = events(&items)
        .into_iter()
        .map(|event| serde_json::to_value(&event.body).unwrap())
        .find(is_ended)
        .unwrap();
    assert_eq!(ended["reason"], "exited", "the person ended it");

    // The tab is gone; the removal it asked for waits for that `claude`, and is answered.
    let question = json!({"chat": chat, "question": {"type": "worktree_remove",
        "path": "/Users/me/app/.claude/worktrees/fix", "force": false, "wait": true}});
    let asking = served
        .app
        .call::<method::ChatAsk>(serde_json::from_value(question).unwrap());
    let answering = async {
        let asked = commands_until(&served.run.bridge(&running.host), |command| {
            command["type"] == "worktree_remove"
        })
        .await;
        let request = asked.last().unwrap()["requestId"].clone();
        served.run.say(
            &running.host,
            &[
                json!({"type": "worktree_removed", "requestId": request, "ok": true,
                "reason": "", "isBranchDeleted": true}),
            ],
        );
    };
    let (answer, ()) = tokio::join!(asking, answering);
    let answer = serde_json::to_value(answer.unwrap()).unwrap();
    assert_eq!(answer["replies"][0]["ok"], true, "{answer}");
    assert!(
        !served.run.ctl_file("claude-2.args").exists(),
        "no other claude started in the worktree"
    );
    let host = host_of(&served, &running.host).await;
    assert_eq!(host.recovery, None);
    assert_eq!(host.state, ChatHostState::Live);
    served.stop().await;
}
