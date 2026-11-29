//! What the daemon keeps of a conversation it runs, through the chat service: after a restart
//! the tab's host comes back as the daemon's engine's, naming its conversation, and [繼續] in a
//! new tab takes the session up with the queue it had, images and all, from the host it last
//! ran in; and `chatHost.end` takes `conversation.json` away with the host.

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_client::ChatWatchItem;
use cm_proto::chat::{AddChatImage, ChatCommandResult, ChatListQuery, ChatOpened};
use cm_proto::{ChatHostEndedBy, ChatHostState, ChatHostTarget, Event, ViewerPlace, method};
use serde_json::{Value, json};

use crate::common::next_event;
use crate::served::{Served, eventually, has, next, until};
use crate::support::{SESSION, commands_until, contains, event, file_until};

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
    assert_eq!(commands.last().unwrap()["text"], "first, later ");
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
