//! What the computer checks of a phone's command beyond its switches, against the
//! conversation as it stands: an answer given on a notification, a switch made at the computer
//! between the check and the service carrying the command out, `acceptEdits`, `auto` and
//! `bypass` and the switch to answer, and the phone saying it saw a conversation.

use cm_chat_proto::PermissionModeId;
use cm_proto::UpdatePairedPhone;
use cm_remote::api::{ApiError, PhoneCapability};
use serde_json::json;

use super::api::{chat_json, command, connected, forbidden, notified, permission};
use crate::remote::testing::chats::{account, chat, live};

/// A phone that answers on a notification says what it showed; the answer lands only when that
/// is what this computer sent for the card, and the card is as it was then. One that says
/// nothing is answered as before.
#[tokio::test(start_paused = true)]
async fn an_answer_on_a_notification_says_what_it_showed() {
    let mut api = connected().await;
    let card = permission("request-1", "git status");
    api.notes
        .set_notified(api.id, &chat(), "request-1", notified(&card, [7; 16]));
    let mut state = live(PermissionModeId::Default);
    state.cards = vec![card.clone()];
    api.chats.set(chat(), state);
    let allow = |key: &str, seen: Option<&str>| {
        let mut body = command(
            key,
            json!({"kind": "answer", "card": "request-1",
                   "answer": {"kind": "permission", "decision": "allow"}}),
        );
        if let Some(seen) = seen {
            body["seen"] = json!(seen);
        }
        body
    };
    let other = cm_remote::api::SeenDigest::from_bytes([8; 16]).to_hex();
    assert_eq!(
        api.call("chat.command", allow("a1", Some(&other))).await,
        Err(ApiError::Invalid {
            field: "seen".to_owned()
        })
    );
    assert!(!api.chats.calls().contains(&"command"));
    let sent = cm_remote::api::SeenDigest::from_bytes([7; 16]).to_hex();
    assert!(
        api.call("chat.command", allow("a2", Some(&sent)))
            .await
            .is_ok()
    );
    assert_eq!(
        api.chats
            .checked()
            .last()
            .and_then(|checked| checked.card.clone()),
        Some(card.card.ask),
        "the service holds the answer to the card as it was checked"
    );
    assert!(api.call("chat.command", allow("a3", None)).await.is_ok());
}

/// Between the check and the service carrying a message out, the person at the computer may
/// switch the conversation to full access: the service turns away a command whose conversation
/// no longer stands as checked, and checked again, a phone without full access is refused. Were
/// the check only made before, the message would have gone into a conversation that runs
/// commands without asking.
#[tokio::test(start_paused = true)]
async fn a_switch_made_at_the_computer_after_the_check_turns_the_message_away() {
    let mut api = connected().await;
    api.chats.stale_first(live(PermissionModeId::Default));
    api.chats.set(chat(), live(PermissionModeId::Bypass));
    let send = command("s1", json!({"kind": "send", "text": "go on"}));
    assert_eq!(
        api.call("chat.command", send).await,
        forbidden(PhoneCapability::FullAccess)
    );
    assert!(
        api.chats.commands().is_empty(),
        "nothing was carried out in the conversation that changed"
    );
    assert_eq!(
        api.chats.checked().first().map(|checked| checked.mode),
        Some(Some(PermissionModeId::Default)),
        "the command went with what its check saw"
    );

    // The same with a switch the phone may follow: checked again, it goes through.
    api.chats.stale_first(live(PermissionModeId::Default));
    api.chats.set(chat(), live(PermissionModeId::Plan));
    let send = command("s2", json!({"kind": "send", "text": "go on"}));
    assert!(api.call("chat.command", send).await.is_ok());
    assert_eq!(api.chats.commands().len(), 1);
}

/// `acceptEdits` lets Claude change the project's settings and hooks without asking: a phone
/// whose switch to answer is off may not take a conversation there or keep it going there.
#[tokio::test(start_paused = true)]
async fn accepting_edits_needs_the_switch_to_answer() {
    let mut api = connected().await;
    api.switches(false, false).await;
    api.chats.set(chat(), live(PermissionModeId::Default));
    let into_edits = command("m1", json!({"kind": "setMode", "mode": "acceptEdits"}));
    assert_eq!(
        api.call("chat.command", into_edits).await,
        forbidden(PhoneCapability::Answer)
    );
    assert_eq!(
        api.call(
            "chat.start",
            json!({"account": account(), "folder": "f-app", "key": "s1", "text": "hi",
                   "mode": "acceptEdits"}),
        )
        .await,
        forbidden(PhoneCapability::Answer)
    );
    api.chats.set(chat(), live(PermissionModeId::AcceptEdits));
    let send = command("s1", json!({"kind": "send", "text": "go on"}));
    assert_eq!(
        api.call("chat.command", send).await,
        forbidden(PhoneCapability::Answer)
    );
    assert!(api.chats.commands().is_empty());
    let calm = command("m2", json!({"kind": "setMode", "mode": "default"}));
    assert!(api.call("chat.command", calm).await.is_ok());
}

/// `auto` and `bypass` run commands without asking, so no permission request is left to answer
/// there: full access builds on the switch to answer, so a phone can't have it without, and one
/// without the switch to answer may not take a conversation there, start one there, keep one
/// going there or be offered them, and may still bring one back. With both switches it goes.
#[tokio::test(start_paused = true)]
async fn auto_and_bypass_need_the_switch_to_answer_as_well() {
    let mut api = connected().await;
    let refused = api
        .harness
        .remote
        .set_phone(UpdatePairedPhone {
            phone: api.id.to_string(),
            name: None,
            can_send: None,
            can_answer: Some(false),
            can_use_full_access: Some(true),
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap_err();
    assert_eq!(refused.param("needs"), Some("canAnswer"));
    api.switches(false, false).await;
    api.chats.set(chat(), live(PermissionModeId::Default));
    let into = [
        command("m1", json!({"kind": "setMode", "mode": "auto"})),
        command(
            "m2",
            json!({"kind": "setMode", "mode": "bypass", "confirmDangerous": true}),
        ),
    ];
    for body in &into {
        assert_eq!(
            api.call("chat.command", body.clone()).await,
            forbidden(PhoneCapability::Answer),
            "{body}"
        );
    }
    assert_eq!(
        api.call(
            "chat.start",
            json!({"account": account(), "folder": "f-app", "key": "s1", "text": "hi",
                   "mode": "auto"}),
        )
        .await,
        forbidden(PhoneCapability::Answer)
    );

    // Switched at the computer: only the computer knows the mode, and it refuses the message.
    api.chats.set(chat(), live(PermissionModeId::Bypass));
    let send = command("s1", json!({"kind": "send", "text": "go on"}));
    assert_eq!(
        api.call("chat.command", send.clone()).await,
        forbidden(PhoneCapability::Answer)
    );
    assert!(api.chats.commands().is_empty());
    assert!(api.chats.starts().is_empty());
    let calm = command("c1", json!({"kind": "setMode", "mode": "default"}));
    assert!(api.call("chat.command", calm).await.is_ok());

    let options = api
        .call("account.options", json!({"account": account()}))
        .await
        .unwrap();
    let allowed: Vec<(&str, bool)> = options["modes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|mode| {
            (
                mode["id"].as_str().unwrap(),
                mode["isAllowed"].as_bool().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        allowed,
        [
            ("default", true),
            ("acceptEdits", false),
            ("plan", true),
            ("auto", false),
            ("bypass", false)
        ]
    );

    api.switches(true, true).await;
    assert!(api.call("chat.command", send).await.is_ok());
    assert!(api.call("chat.command", into[0].clone()).await.is_ok());
}

/// `chat.seen` reaches the chat service, which says so to every viewer; a phone that may not view
/// may not say it.
#[tokio::test(start_paused = true)]
async fn a_phone_says_it_saw_a_conversation() {
    let mut api = connected().await;
    api.call("chat.seen", json!({"chat": chat_json()}))
        .await
        .unwrap();
    assert!(api.chats.calls().contains(&"seen"));
    assert_eq!(
        api.call("chat.seen", json!({"chat": chat_json(), "extra": 1}))
            .await,
        Err(ApiError::Invalid {
            field: "body".to_owned()
        })
    );
}

/// A new conversation that names no mode starts in the account's default: that one is checked,
/// `acceptEdits` needs the switch to answer, and the conversation starts in the very mode checked,
/// whatever the default became meanwhile. A phone that may not use the default starts in the
/// CLI's `default` instead of being turned away; one that names the mode is checked as it asked.
#[tokio::test(start_paused = true)]
async fn a_new_conversation_starts_in_the_default_mode_it_was_checked_in() {
    let mut api = connected().await;
    api.machine
        .set_default_mode(Some(PermissionModeId::AcceptEdits));
    let start =
        |key: &str| json!({"account": account(), "folder": "f-app", "key": key, "text": "hi"});
    api.call("chat.start", start("s1")).await.unwrap();
    assert_eq!(
        api.chats.starts().pop().map(|start| start.mode),
        Some(Some(PermissionModeId::AcceptEdits)),
        "the mode checked, named"
    );
    api.switches(false, false).await;
    api.call("chat.start", start("s2")).await.unwrap();
    assert_eq!(
        api.chats.starts().pop().map(|start| start.mode),
        Some(Some(PermissionModeId::Default)),
        "a default this phone may not use gives way"
    );
    let mut named = start("s3");
    named["mode"] = json!("acceptEdits");
    assert_eq!(
        api.call("chat.start", named).await,
        forbidden(PhoneCapability::Answer)
    );
}

/// Where Claude does not ask (`dontAsk`) it does less than in `default`: a phone needs no more
/// switches there. No phone knows the mode, and each would take it for one that needs full
/// access, so it hears `default`; the computer's own checks go by the mode itself.
#[tokio::test(start_paused = true)]
async fn where_claude_does_not_ask_a_phone_is_served_as_in_the_default_mode() {
    let mut api = connected().await;
    api.switches(false, false).await;
    api.chats.set(chat(), live(PermissionModeId::DontAsk));
    let send = command("s1", json!({"kind": "send", "text": "go on"}));
    api.call("chat.command", send).await.unwrap();
    assert_eq!(
        api.chats.checked().pop().map(|checked| checked.mode),
        Some(Some(PermissionModeId::DontAsk)),
        "checked as it is"
    );

    api.machine
        .set_default_mode(Some(PermissionModeId::DontAsk));
    let options = api
        .call("account.options", json!({"account": account()}))
        .await
        .unwrap();
    assert_eq!(options["mode"], "default");
    let start = json!({"account": account(), "folder": "f-app", "key": "n1", "text": "hi"});
    api.call("chat.start", start).await.unwrap();
    assert_eq!(
        api.chats.starts().pop().map(|start| start.mode),
        Some(Some(PermissionModeId::DontAsk)),
        "started as the account's settings say"
    );
}
