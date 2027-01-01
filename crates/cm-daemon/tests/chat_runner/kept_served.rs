//! What the daemon keeps of a conversation it runs, through the chat service: after a restart
//! the tab's host comes back as the daemon's engine's, naming its conversation, and [繼續] in a
//! new tab takes the session up with the queue it had, images and all, from the host it last
//! ran in, and says so when its last turn was cut off; and `chatHost.end` takes
//! `conversation.json` away with the host.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::ChatWatchItem;
use cm_daemon::testing::open_in_linux;
use cm_proto::chat::{AddChatImage, ChatCommandResult, ChatListQuery, ChatOpened};
use cm_proto::{
    ChatHostEndedBy, ChatHostState, ChatHostTarget, DesktopAnswer, Event, RenameConversation,
    StopInstance, ViewerPlace, method,
};
use serde_json::{Value, json};

use crate::claude_desktop;
use crate::common::next_event;
use crate::recovery_support::{host_of, notices, running, start_turn};
use crate::served::{Served, eventually, has, next, until};
use crate::support::{NEXT, SESSION, commands_until, contains, event, file_until};

const PNG: &[u8] = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x01\0\0\0\x01";

fn folder(served: &Served, host: &str) -> std::path::PathBuf {
    served.run.daemon.paths.data_dir().join("chats").join(host)
}

fn images_in(folder: &std::path::Path) -> usize {
    std::fs::read_dir(folder.join("images")).map_or(0, |entries| entries.count())
}

fn kept(folder: &std::path::Path) -> Value {
    serde_json::from_slice(&std::fs::read(folder.join("conversation.json")).unwrap()).unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn after_a_restart_the_next_tab_takes_the_session_up_with_its_queue() {
    let served = Served::start().await;
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (first, started) = served.start_chat(resume.clone()).await;
    served.hello(&first, 1, SESSION).await;
    let mut watching = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut watching).await;
    served.run.say(
        &first,
        &[event(
            json!({"kind": "turn_start", "turn": "t1", "session": SESSION}),
        )],
    );
    until(&mut watching, |item| {
        has(item, |event| {
            event["kind"] == "statusChanged" && event["status"]["state"] == "replying"
        })
    })
    .await;
    let image = served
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
    let sends = [
        json!({"kind": "send", "text": "first, later"}),
        json!({"kind": "send", "text": "then this", "images": [image.id]}),
    ];
    let mut queued = Vec::new();
    for (index, send) in sends.into_iter().enumerate() {
        let key = format!("k{index}");
        queued.push(
            served
                .command(&started.chat, &key, send, None)
                .await
                .unwrap(),
        );
    }
    assert!(
        queued
            .iter()
            .all(|result| matches!(result, ChatCommandResult::Queued { .. })),
        "a turn runs: {queued:?}"
    );
    let old = folder(&served, &first);
    file_until(&old.join("conversation.json"), |bytes| {
        contains(bytes, b"\"k1\"")
    })
    .await;
    assert_eq!(images_in(&old), 1);

    let served = served.restart().await;
    // The tab's host comes back ended, as the daemon's engine's: the tab goes back that way.
    let hosts = served.run.hosts().await;
    let back = hosts.iter().find(|host| host.id == first).unwrap();
    assert!(matches!(
        back.state,
        ChatHostState::Ended {
            ended_by: ChatHostEndedBy::DaemonRestarted
        }
    ));
    assert_eq!(back.engine, cm_model::ChatEngine::Daemon);
    assert_eq!(back.chat.as_ref(), Some(&started.chat));
    let mut events = served.run.client.subscribe(None).await.unwrap();
    let (second, again) = served.start_chat(resume).await;
    // The tab's terminal pane hears that `claude` has a terminal to watch.
    next_event(&mut events, |event| {
        matches!(event, Event::ChatHostChanged(host)
            if host.id == second && host.terminal.is_some() && host.engine == cm_model::ChatEngine::Daemon)
    })
    .await;
    assert_ne!(second, first);
    assert_eq!(again.chat, started.chat, "the same session, taken up");
    let args = file_until(&served.run.ctl_file("claude-2.args"), |bytes| {
        !bytes.is_empty()
    })
    .await;
    let args: Vec<String> = serde_json::from_slice(&args).unwrap();
    assert!(args.ends_with(&["--resume".into(), SESSION.into()]));
    let mut tab = served.watch(&again.chat, "main", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a snapshot");
    };
    let is_back = |queue: &Value| {
        queue.as_array().is_some_and(|queue| {
            queue
                .iter()
                .map(|entry| entry["key"].as_str().unwrap_or_default())
                .eq(["k0", "k1"])
        })
    };
    if !is_back(&serde_json::to_value(&snapshot.queue).unwrap()) {
        until(&mut tab, |item| {
            has(item, |event| {
                event["kind"] == "queueChanged" && is_back(&event["queue"])
            })
        })
        .await;
    }
    // Whoever sent it may not have heard that it was taken before the daemon went.
    let resent = json!({"kind": "send", "text": "first, later"});
    assert_eq!(
        served
            .command(&again.chat, "k0", resent, None)
            .await
            .unwrap(),
        ChatCommandResult::Queued { position: 1 }
    );
    let new = folder(&served, &second);
    assert_eq!(
        images_in(&new),
        1,
        "the waiting image moved with its message"
    );
    eventually(|| async { kept(&old)["queue"].as_array().is_some_and(Vec::is_empty) }).await;

    // Once `claude` can take them, they go in order.
    served.hello(&second, 2, SESSION).await;
    let commands = commands_until(&served.run.bridge(&second), |command| {
        command["type"] == "fill_prompt"
    })
    .await;
    assert_eq!(commands.last().unwrap()["text"], "first, later ", "once");
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_used_up_limit_keeps_stays_kept_after_a_restart() {
    let served = Served::start().await;
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (first, started) = served.start_chat(resume.clone()).await;
    served.hello(&first, 1, SESSION).await;
    let mut watching = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut watching).await;
    let turn_start = json!({"kind": "turn_start", "turn": "t1", "session": SESSION});
    served.run.say(&first, &[event(turn_start)]);
    until(&mut watching, |item| {
        has(item, |event| {
            event["kind"] == "statusChanged" && event["status"]["state"] == "replying"
        })
    })
    .await;
    let send = json!({"kind": "send", "text": "later"});
    let queued = served.command(&started.chat, "k1", send, None).await;
    assert_eq!(queued.unwrap(), ChatCommandResult::Queued { position: 1 });
    let used_up =
        json!([{"kind": "five_hour", "percentUsed": 100, "resetsAt": "2099-01-01T03:00:00Z"}]);
    let words = "You've hit your 5-hour limit \u{b7} resets 11am (Asia/Taipei)";
    served.run.say(
        &first,
        &[
            event(json!({"kind": "usage", "rateLimits": used_up})),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "error", "detail": words})),
        ],
    );
    let file = folder(&served, &first).join("conversation.json");
    file_until(&file, |bytes| contains(bytes, b"\"limit\"")).await;

    let served = served.restart().await;
    let (second, again) = served.start_chat(resume).await;
    served.hello(&second, 2, SESSION).await;
    let mut tab = served.watch(&again.chat, "main", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a snapshot");
    };
    let waiting: Vec<_> = snapshot.queue.iter().collect();
    assert_eq!(waiting.len(), 1);
    assert!(waiting[0].is_failed, "it waits for the person");

    let retry = json!({"kind": "retry"});
    served
        .command(&again.chat, "r1", retry, None)
        .await
        .unwrap();
    let is_fill = |command: &Value| command["type"] == "fill_prompt" && command["over"].is_null();
    let commands = commands_until(&served.run.bridge(&second), is_fill).await;
    let fills: Vec<_> = commands.iter().filter(|command| is_fill(command)).collect();
    assert_eq!(fills.len(), 1);
    assert_eq!(fills[0]["text"], "later ");
    eventually(|| async {
        !contains(
            &std::fs::read(folder(&served, &second).join("conversation.json")).unwrap(),
            b"\"limit\"",
        )
    })
    .await;
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_a_stop_left_unsent_stays_unsent_after_a_restart() {
    let served = Served::start().await;
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (first, started) = served.start_chat(resume.clone()).await;
    served.hello(&first, 1, SESSION).await;
    let is_fill = |command: &Value| command["type"] == "fill_prompt" && command["over"].is_null();
    let send = json!({"kind": "send", "text": "not yet"});
    served
        .command(&started.chat, "k1", send, None)
        .await
        .unwrap();
    commands_until(&served.run.bridge(&first), is_fill).await;
    // Before its Enter: it comes back, not sent.
    let stop = json!({"kind": "stop"});
    served
        .command(&started.chat, "s1", stop, None)
        .await
        .unwrap();
    let file = folder(&served, &first).join("conversation.json");
    file_until(&file, |bytes| contains(bytes, b"\"isHeld\":true")).await;

    let served = served.restart().await;
    let (second, again) = served.start_chat(resume).await;
    served.hello(&second, 2, SESSION).await;
    let mut tab = served.watch(&again.chat, "main", ViewerPlace::Tab).await;
    let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
        panic!("a snapshot");
    };
    let waiting: Vec<_> = snapshot.queue.iter().collect();
    assert_eq!(waiting.len(), 1, "nothing went by itself");
    assert!(waiting[0].is_failed, "it still says that it was not sent");

    let retry = json!({"kind": "retry"});
    served
        .command(&again.chat, "r1", retry, None)
        .await
        .unwrap();
    let commands = commands_until(&served.run.bridge(&second), is_fill).await;
    let fills: Vec<_> = commands.iter().filter(|command| is_fill(command)).collect();
    assert_eq!(fills.len(), 1);
    assert_eq!(fills[0]["text"], "not yet ");
    served.stop().await;
}

/// Its log went with the daemon: only what was kept knows where it stopped.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_a_turn_a_restart_cut_off_is_told_of_once_its_conversation_is_taken_up() {
    const STOPPED: &str = "2f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let served = Served::start().await;
    let turns = [
        (SESSION, None),
        (NEXT, Some("end_turn")),
        (STOPPED, Some("aborted")),
    ];
    let resume = |session: &str| json!({"resume": {"session": session, "isFork": false}});
    let mut hosts = Vec::new();
    for (run, (session, end)) in (1..).zip(turns) {
        let (host, _) = served.start_chat(resume(session)).await;
        served.hello(&host, run, session).await;
        let start = json!({"kind": "turn_start", "turn": "t1", "session": session});
        served.run.say(&host, &[event(start)]);
        if let Some(reason) = end {
            let over = json!({"kind": "turn_end", "turn": "t1", "reason": reason, "detail": ""});
            served.run.say(&host, &[event(over)]);
        }
        let word = end.map_or("isTurnUnfinished", |_| "isUnseen");
        let wanted = format!("\"{word}\":true");
        let file = folder(&served, &host).join("conversation.json");
        file_until(&file, |bytes| contains(bytes, wanted.as_bytes())).await;
        hosts.push(host);
    }

    let served = served.restart().await;
    for ((session, end), old) in turns.into_iter().zip(hosts) {
        let (_, again) = served.start_chat(resume(session)).await;
        let mut tab = served.watch(&again.chat, "main", ViewerPlace::Tab).await;
        let ChatWatchItem::Opened(ChatOpened::Snapshot(snapshot)) = next(&mut tab).await else {
            panic!("a snapshot");
        };
        let told = end.map_or(vec!["turn_interrupted"], |_| Vec::new());
        assert_eq!(notices(&snapshot), told, "{end:?}");
        // From here on it is the new host's to say.
        let left = kept(&folder(&served, &old));
        assert!(left.get("isTurnUnfinished").is_none(), "{left}");
    }
    served.stop().await;
}

/// Its bridge is gone before its `claude`, whose end alone says that the person wanted it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_stopped_to_go_on_in_claude_desktop_was_not_cut_off() {
    let served = Served::start().await;
    std::fs::write(served.run.ctl_file("claude-1.stubborn"), "").unwrap();
    let mut running = running(&served, 1).await;
    start_turn(&served, &mut running).await;
    let instance = host_of(&served, &running.host).await.instance;
    let mut desktop = claude_desktop::open(&served.run.daemon, "Work", instance).await;
    let taking = async {
        claude_desktop::next_link(&mut desktop).await;
        let theirs = claude_desktop::registered(11, SESSION, "idle", true);
        open_in_linux(served.run.daemon.paths.data_dir(), instance, vec![theirs]).unwrap();
    };
    let handing = claude_desktop::hand(&served.app, "Work", SESSION, true);
    let (answer, ()) = tokio::join!(handing, taking);
    assert_eq!(answer.unwrap(), DesktopAnswer::Opened);

    let file = folder(&served, &running.host).join("conversation.json");
    let left = file_until(&file, |bytes| contains(bytes, b"\"endedBy\"")).await;
    assert!(!contains(&left, b"isTurnUnfinished"));
    served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn ending_the_host_takes_what_was_kept_of_its_conversation_away() {
    let served = Served::start().await;
    let (host, started) = served.start_chat(json!({})).await;
    served.hello(&host, 1, &started.chat.session).await;
    let mut tab = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    let kept_at = folder(&served, &host).join("conversation.json");
    file_until(&kept_at, |bytes| !bytes.is_empty()).await;

    served
        .app
        .call::<method::ChatHostEnd>(ChatHostTarget { host: host.clone() })
        .await
        .unwrap();
    eventually(|| async { !kept_at.exists() }).await;
    let deadline = tokio::time::Instant::now() + crate::support::WAIT;
    loop {
        match tokio::time::timeout_at(deadline, tab.next_item()).await {
            Ok(Some(_)) => {}
            Ok(None) => break,
            Err(_) => panic!("the viewer was never let go"),
        }
    }
    eventually(|| async {
        served
            .app
            .call::<method::ChatList>(ChatListQuery::default())
            .await
            .unwrap()
            .live
            .is_empty()
    })
    .await;
    served.stop().await;
}

/// The hosts said to hold a conversation nothing was ever sent in.
async fn blank(served: &Served) -> Vec<String> {
    let hosts = served.run.hosts().await.into_iter();
    hosts
        .filter(|host| host.is_blank)
        .map(|host| host.id)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_conversation_nothing_was_sent_in_says_so_once_it_ended() {
    let served = Served::start().await;
    let mut hosts = Vec::new();
    for _ in 0..3 {
        let (host, started) = served.start_chat(json!({})).await;
        hosts.push((host, started.chat));
    }
    let [(untouched, _), (_, title), (waiting, chat)] = hosts.as_slice() else {
        unreachable!()
    };
    let is_kept_blank = |bytes: &[u8]| contains(bytes, b"\"isBlank\":true");
    for (host, _) in &hosts {
        file_until(
            &folder(&served, host).join("conversation.json"),
            is_kept_blank,
        )
        .await;
    }
    assert!(blank(&served).await.is_empty(), "they run");
    served
        .app
        .call::<method::ConversationsRename>(RenameConversation {
            instance: title.instance.to_string(),
            session: title.session.clone(),
            title: Some("Release notes".into()),
        })
        .await
        .unwrap();
    // From a phone or a window that is gone: only the daemon knows of it.
    let send = json!({"kind": "send", "text": "not lost"});
    served.command(chat, "k0", send, None).await.unwrap();
    file_until(
        &folder(&served, waiting).join("conversation.json"),
        |bytes| !is_kept_blank(bytes),
    )
    .await;

    let work = StopInstance {
        instance: title.instance.to_string(),
        force: false,
    };
    served.app.call::<method::InstanceStop>(work).await.unwrap();
    eventually(|| async {
        let hosts = served.run.hosts().await;
        let mut states = hosts.iter().map(|host| &host.state);
        states.all(|state| matches!(state, ChatHostState::Ended { .. }))
    })
    .await;
    // Neither the one with the person's own name nor the one whose words wait.
    assert_eq!(blank(&served).await, std::slice::from_ref(untouched));
    let served = served.restart().await;
    assert_eq!(blank(&served).await, std::slice::from_ref(untouched));
    served.stop().await;
}
