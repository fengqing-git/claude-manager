//! A conversation a desktop tab started on the daemon's engine, with a phone on it too: while
//! the app is away the phone goes on with the same `claude`, the app coming back sees what the
//! phone said, and only the tab's close ends it, which the phone hears at once.

use cm_proto::{ChatHostTarget, ViewerPlace, method};
use serde_json::json;

use crate::served::next;
use crate::setup::Computer;
use crate::support::{commands_until, event};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tab_and_a_phone_stay_on_one_conversation_until_the_tab_closes() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let (host, started) = computer.served.start_chat(json!({})).await;
    let chat = started.chat.clone();
    computer.served.hello(&host, 1, &chat.session).await;
    let wire = serde_json::to_value(&chat).unwrap();
    let tab = computer.served.watch(&chat, "main", ViewerPlace::Tab).await;
    let opened = phone
        .call("chat.open", json!({"chat": wire}))
        .await
        .unwrap();
    let stream = opened["subscription"].as_u64().unwrap();

    // The app quits: its tab stops watching, the conversation and the phone go on.
    drop(tab);
    let send = json!({"chat": wire, "key": "p-away", "action": {"kind": "send",
        "text": "while the app is away"}});
    let sent = phone.call("chat.command", send).await.unwrap();
    assert_eq!(sent["outcome"], "done");
    let bridge = computer.served.run.bridge(&host);
    commands_until(&bridge, |command| command["type"] == "fill_prompt").await;
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": chat.session})),
            event(
                json!({"kind": "user", "text": "while the app is away", "origin": "composer",
                "images": 0}),
            ),
            event(json!({"kind": "turn_end", "turn": "t1", "reason": "end_turn", "detail": ""})),
        ],
    );
    phone
        .until(stream, |event| {
            event["kind"] == "itemAdded" && event["item"]["body"]["kind"] == "turnEnd"
        })
        .await;

    // The app comes back to the same conversation and sees what the phone said.
    let mut back = computer.served.watch(&chat, "main", ViewerPlace::Tab).await;
    let snapshot = serde_json::to_value(match next(&mut back).await {
        cm_client::ChatWatchItem::Opened(opened) => opened,
        other => panic!("a snapshot first: {other:?}"),
    })
    .unwrap();
    assert!(
        snapshot.to_string().contains("while the app is away"),
        "{snapshot}"
    );

    // Closing the tab ends it: the phone hears so, and sends no more to it.
    computer
        .served
        .app
        .call::<method::ChatHostEnd>(ChatHostTarget { host: host.clone() })
        .await
        .unwrap();
    phone.until(stream, |event| event["kind"] == "ended").await;
    let late = json!({"chat": wire, "key": "p-late", "action": {"kind": "send", "text": "late"}});
    assert!(phone.call("chat.command", late).await.is_err());
    assert!(
        !computer.served.run.ctl_file("claude-2.args").exists(),
        "one `claude` all along"
    );
    computer.served.stop().await;
}
