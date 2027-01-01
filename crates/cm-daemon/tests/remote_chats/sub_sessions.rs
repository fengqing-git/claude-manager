//! A sub-session's start card on a paired phone, the whole way: a phone that declared
//! `subSessions` sees the card and skips it with 回答 alone, while Start needs all four switches;
//! one that did not declare it hears none of the new fields and cannot answer it. And a saved
//! conversation a phone takes up is the sub-session of whom the list has it under.

use std::time::Duration;

use cm_proto::{
    ChatRecord, LinkConversation, NewChatHost, RemoteAction, RemoteActivityQuery, RemoteOutcome,
    method,
};
use cm_remote::api::{ApiError, PhoneCapability};
use serde_json::{Value, json};

use crate::accounts::{account, record, synced};
use crate::common::{canonical, ready_instance, share};
use crate::real_plugin::allow_full_access;
use crate::resumed::{host_of, resume};
use crate::setup::{Computer, PhoneLink};
use crate::support::{SESSION, commands_until, contains, event, file_until};

const CHILD: &str = "8a4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";

fn start_request(id: &str) -> Value {
    json!({"type": "permission", "id": id, "kind": "session", "tool": "mcp__cm__start_session",
        "input": {"title": "Fix CI", "prompt": "Make CI green", "context": "", "worktree": true,
            "folder": null, "isAsked": false}})
}

fn answer(chat: &Value, key: &str, card: &str, is_started: bool) -> Value {
    json!({"chat": chat, "key": key, "action": {"kind": "answer", "card": card,
        "answer": {"kind": "subSession", "isStarted": is_started}}})
}

/// A phone paired to a computer with one conversation of the daemon's, declaring `declared`.
async fn following(declared: &[&str]) -> (Computer, PhoneLink, String, Value) {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    phone
        .call(
            "computer.get",
            json!({"chat": {"protocol": 1, "capabilities": declared}}),
        )
        .await
        .unwrap();
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, started) = computer.served.start_chat(resume).await;
    computer.served.hello(&host, 1, SESSION).await;
    let chat = serde_json::to_value(&started.chat).unwrap();
    (computer, phone, host, chat)
}

/// The waiting card `card` as the phone's snapshot shows it, once it is there.
async fn card_on_phone(phone: &mut PhoneLink, chat: &Value, card: &str) -> Value {
    let deadline = tokio::time::Instant::now() + crate::common::WAIT;
    loop {
        let opened = phone
            .call("chat.open", json!({"chat": chat}))
            .await
            .unwrap();
        let found = opened["opened"]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|item| item["id"] == card && item["body"]["state"]["state"] == "pending")
            .cloned();
        if let Some(item) = found {
            return item;
        }
        assert!(tokio::time::Instant::now() < deadline, "no card: {opened}");
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// What the plugin of `host` was answered for request `id`.
async fn answered(computer: &Computer, host: &str, id: &str) -> Value {
    commands_until(&computer.served.run.bridge(host), |command| {
        command["type"] == "answer" && command["id"] == id
    })
    .await
    .into_iter()
    .rfind(|command| command["type"] == "answer" && command["id"] == id)
    .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_skips_a_start_with_answer_and_starts_one_only_with_full_access() {
    let (computer, mut phone, host, chat) = following(&["subSessions"]).await;
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            start_request("s-1"),
        ],
    );
    let item = card_on_phone(&mut phone, &chat, "request-s-1").await;
    let ask = &item["body"]["ask"];
    assert_eq!(ask["kind"], "subSession");
    assert_eq!(ask["title"], "Fix CI");
    assert_eq!(ask["isWorktree"], true);
    assert_eq!(ask["prompt"], "", "the task is for a phone given fullItems");
    assert!(ask.get("folder").is_none());

    assert_eq!(
        phone
            .call("chat.command", answer(&chat, "a1", "request-s-1", true))
            .await,
        Err(ApiError::NotAllowed {
            capability: PhoneCapability::FullAccess
        })
    );
    phone
        .call("chat.command", answer(&chat, "a2", "request-s-1", false))
        .await
        .unwrap();
    let skipped = answered(&computer, &host, "s-1").await;
    assert_eq!(
        (
            skipped["decision"].as_str(),
            skipped["answers"]["outcome"].as_str()
        ),
        (Some("deny"), Some("skipped"))
    );

    computer.served.run.say(&host, &[start_request("s-2")]);
    card_on_phone(&mut phone, &chat, "request-s-2").await;
    allow_full_access(&computer, &phone).await;
    phone
        .call("chat.command", answer(&chat, "a3", "request-s-2", true))
        .await
        .unwrap();
    let started = answered(&computer, &host, "s-2").await;
    assert_eq!(
        (
            started["decision"].as_str(),
            started["answers"]["outcome"].as_str()
        ),
        (Some("allow"), Some("started"))
    );

    // The computer's log of the phone shows each answer, the refused one too.
    let activity = computer
        .served
        .app
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: phone.id.clone(),
            limit: None,
        })
        .await
        .unwrap();
    let answers: Vec<RemoteOutcome> = activity
        .iter()
        .filter(|entry| entry.action == RemoteAction::SubSession)
        .map(|entry| entry.outcome)
        .collect();
    assert_eq!(
        answers,
        [
            RemoteOutcome::Succeeded,
            RemoteOutcome::Succeeded,
            RemoteOutcome::Refused
        ],
        "the newest first: {activity:?}"
    );
    computer.served.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_that_did_not_declare_sub_sessions_hears_none_of_it_and_cannot_answer() {
    let (computer, mut phone, host, chat) = following(&[]).await;
    computer.served.run.say(
        &host,
        &[
            event(json!({"kind": "turn_start", "turn": "t1", "session": SESSION})),
            start_request("s-3"),
        ],
    );
    let item = card_on_phone(&mut phone, &chat, "request-s-3").await;
    assert_eq!(
        item["body"]["ask"],
        json!({"kind": "subSession", "title": "Fix CI", "prompt": ""})
    );
    let refused = phone
        .call("chat.command", answer(&chat, "a1", "request-s-3", false))
        .await;
    assert!(refused.is_err(), "{refused:?}");
    computer.served.stop().await;
}

/// The phone says nothing of whose it is: the links do. The account it goes on in was never told,
/// and goes by what the other one was that lists it too, whichever of them the phone names.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn one_a_phone_takes_up_is_the_sub_session_of_whom_the_list_has_it_under() {
    for names_its_own in [true, false] {
        let mut computer = Computer::start().await;
        let mut phone = computer.pair().await;
        let run = &computer.served.run;
        let told = account(&run.client, "Work").await;
        let own = ready_instance(&run.client, "Work2").await.instance.id;
        share(&run.client, run.project.path(), own).await;
        for id in [told, own] {
            synced(&run.client, id).await;
        }
        let folder = canonical(run.project.path()).to_str().unwrap().to_owned();
        let library = run.daemon.home().join(".claude").join("projects");
        for session in [SESSION, CHILD] {
            record(&library, &folder, session, "cli");
        }
        let origin = cm_conversations::Origin {
            session: CHILD.into(),
            project: cm_conversations::project_key(&folder),
            account: own.to_string(),
            at: 1,
        };
        let origins = computer.data().join("instances").join(own.to_string());
        std::fs::create_dir_all(&origins).unwrap();
        std::fs::write(origins.join("conversation-origins.jsonl"), origin.line()).unwrap();
        let link = LinkConversation {
            instance: "Work".into(),
            session: CHILD.into(),
            parent: Some(SESSION.into()),
            title: None,
        };
        run.client
            .call::<method::ConversationsLink>(link)
            .await
            .unwrap();

        let tab = NewChatHost {
            instance: "Work2".into(),
            cwd: folder,
            record: ChatRecord(json!({"v": 2})),
            provider: None,
        };
        let tab = computer.served.app.call::<method::ChatHostCreate>(tab);
        let host = tab.await.unwrap().id;
        let saved = json!({"resume": {"session": SESSION, "isFork": false}});
        computer.served.start_in(&host, saved).await.unwrap();
        computer.served.hello(&host, 1, SESSION).await;

        let named = if names_its_own { own } else { told };
        let asked = json!({"instance": named.to_string(), "session": CHILD});
        phone
            .call("chat.resume", resume(&asked, "p-child", "go on"))
            .await
            .unwrap();
        let child = host_of(&computer, CHILD).await;
        assert_eq!(child.instance, own);
        // It is so from its start on.
        let kept = computer.data().join("chats").join(&child.id);
        let under = format!("\"parent\":\"{SESSION}\"");
        file_until(&kept.join("conversation.json"), |bytes| {
            contains(bytes, under.as_bytes())
        })
        .await;
        computer.served.hello(&child.id, 2, CHILD).await;
        let list = json!({"type": "permission", "id": "l-1", "kind": "sessions",
            "tool": "mcp__cm__list_sessions", "input": {}});
        computer.served.run.say(&host, &[list]);
        let listed = answered(&computer, &host, "l-1").await;
        let sessions = listed["answers"]["sessions"].as_array().unwrap();
        assert_eq!(sessions.len(), 1, "{listed}");
        assert_eq!(sessions[0]["id"], CHILD, "{listed}");
        computer.served.stop().await;
    }
}
