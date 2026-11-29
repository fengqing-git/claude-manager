//! What a restart of the daemon leaves a phone: its pairing, so that its next session is taken;
//! its notification preferences as it last said them, detail and language included, before it
//! says them again; and the conversation, there to open again once the app takes it up.

use std::time::Duration;

use cm_remote::{PushMessageDetail, PushMessageKind};
use serde_json::json;

use crate::setup::Computer;
use crate::support::{SESSION, event};

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_pairing_the_preferences_and_the_conversation_come_back_after_a_restart() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let prefs = json!({"language": "ja", "isDetailed": true, "kinds": ["needsYou"]});
    phone.call("push.setPrefs", prefs).await.unwrap();
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, started) = computer.served.start_chat(resume.clone()).await;
    computer.served.hello(&host, 1, SESSION).await;
    let chat = serde_json::to_value(&started.chat).unwrap();
    let opened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    assert_eq!(opened["opened"]["status"]["isLive"], true);

    let mut computer = computer.restart().await;
    phone.relay = computer.relay().await;
    let described = phone.connect().await;
    assert_eq!(
        described["chat"]["viewer"]["id"],
        format!("phone-{}", phone.id),
        "the same phone, on its pairing"
    );

    // [繼續] in the app takes the same session up, and the phone opens it live again.
    let (second, again) = computer.served.start_chat(resume).await;
    assert_ne!(second, host);
    assert_eq!(again.chat, started.chat);
    computer.served.hello(&second, 2, SESSION).await;
    let list = phone.call("chat.list", json!({})).await.unwrap();
    assert!(
        list["live"]
            .as_array()
            .unwrap()
            .iter()
            .any(|entry| entry["chat"] == chat),
        "{list}"
    );
    let reopened = phone
        .call("chat.open", json!({"chat": chat}))
        .await
        .unwrap();
    assert_eq!(reopened["opened"]["kind"], "snapshot");

    // Nobody at the computer, a card: notified as the phone last asked, before it asks again.
    computer.served.run.say(
        &second,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            json!({"type": "permission", "id": "p1", "kind": "permission", "tool": "Bash",
                "input": {"command": "make test"}, "canRemember": false}),
        ],
    );
    phone.idle(Duration::from_secs(7)).await;
    let pushed = computer.pushes(&phone.push_key);
    let approval = pushed
        .iter()
        .find(|message| message.kind == PushMessageKind::Approval)
        .expect("a needs-you notification");
    assert!(
        matches!(&approval.detail,
            Some(PushMessageDetail::Command { command, .. }) if command.text == "make test"),
        "with the detail it asked for: {:?}",
        approval.detail
    );
    assert!(
        approval.fallback.starts_with("承認待ち"),
        "in its language: {}",
        approval.fallback
    );
    computer.served.stop().await;
}

/// What `account.options` offers as a new conversation's mode until it is known, within
/// [`crate::common::WAIT`]: the daemon reads it back as it starts. Asked a few times a second,
/// well within the phone's rate.
async fn offered_mode(phone: &mut crate::setup::PhoneLink, account: &serde_json::Value) -> String {
    let until = tokio::time::Instant::now() + crate::common::WAIT;
    loop {
        let options = phone
            .call("account.options", json!({"account": account}))
            .await
            .unwrap();
        let mode = options["mode"].as_str().unwrap_or_default().to_owned();
        if !mode.is_empty() || tokio::time::Instant::now() >= until {
            return mode;
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phones_new_conversation_starts_in_the_desktops_mode_after_a_restart() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    let described = phone.connect().await;
    let account = described["accounts"][0]["id"].clone();
    computer
        .served
        .start_chat(json!({"mode": "acceptEdits"}))
        .await;
    assert_eq!(offered_mode(&mut phone, &account).await, "acceptEdits");
    // A phone's own start, newer, is not the person's choice at the computer.
    let folders = phone
        .call("folder.list", json!({"account": account}))
        .await
        .unwrap();
    phone
        .call(
            "chat.start",
            json!({"account": account, "folder": folders["folders"][0]["id"],
                "key": "p-plan", "text": "plan it", "mode": "plan"}),
        )
        .await
        .unwrap();
    assert_eq!(offered_mode(&mut phone, &account).await, "acceptEdits");

    let mut computer = computer.restart().await;
    phone.relay = computer.relay().await;
    phone.connect().await;
    assert_eq!(
        offered_mode(&mut phone, &account).await,
        "acceptEdits",
        "read back from the conversation the daemon kept"
    );
    computer.served.stop().await;
}
