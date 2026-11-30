//! A menu of Claude Code's own that the chat cannot show (such as `/mcp`'s) holds a goal's
//! terminal: the box turns the person's message away, and once that has gone on for a while the
//! goal says since when (`menuSince`). `closeMenu` from the app closes it with Esc, the message
//! goes in again, and the goal stops saying so. Anything else that holds the keys is refused.

use std::time::Duration;

use cm_client::{Client, ConnectOptions};
use cm_daemon::testing::{ScriptedConversation, time_lead_menus};
use cm_proto::chat::{ChatCommand, ChatRef};
use cm_proto::{ApiError, ClientKind, ErrorCode, TeamGoal, method};
use serde_json::{Value, json};

use crate::common::{WAIT, eventually};
use crate::support::{Leads, Setup, answered, entered, event, hello, is_running};

const ESC: &str = "Type(\"\\u{1b}\")";
const MESSAGE: &str = "Reconnect the docs server";

/// A goal whose lead took its first message and answered it.
async fn running(leads: &mut Leads) -> (TeamGoal, ChatRef, ScriptedConversation) {
    let goal = leads.start_goal("Fix the login page").await;
    let chat = goal.chat.clone().unwrap();
    let work = leads.conversation(&chat).await;
    work.lines(hello());
    leads.goal_event(&goal.id, is_running).await;
    entered(&work, "Fix the login page").await;
    work.lines(answered("t1", "Fix the login page", "Handed it to coding."));
    (goal, chat, work)
}

async fn send(leads: &Leads, chat: &ChatRef, key: &str, text: &str) {
    let command: ChatCommand = serde_json::from_value(json!({
        "chat": chat, "key": key, "action": {"kind": "send", "text": text},
    }))
    .unwrap();
    leads
        .cli
        .call::<method::ChatCommandSend>(command)
        .await
        .unwrap();
}

/// The fills of `text`, once there are `count` of them.
async fn fills(work: &ScriptedConversation, text: &str, count: usize) -> Vec<Value> {
    tokio::time::timeout(WAIT, async {
        loop {
            let found: Vec<Value> = work
                .sent("fill_prompt")
                .into_iter()
                .filter(|fill| fill["text"].as_str().is_some_and(|it| it.contains(text)))
                .collect();
            if found.len() >= count {
                return found;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{count} fills of {text:?}"))
}

fn answer_fill(work: &ScriptedConversation, fill: &Value, refusal: Option<&str>) {
    work.line(event(json!({
        "kind": "prompt_filled", "requestId": fill["requestId"],
        "isFilled": refusal.is_none(), "refusal": refusal,
    })));
}

async fn app(leads: &Leads) -> Client {
    let options = ConnectOptions::existing(ClientKind::Gui, leads.daemon.paths.socket());
    Client::connect(&options).await.unwrap()
}

async fn close_menu(app: &Client, chat: &ChatRef, key: &str) -> Result<(), ApiError> {
    let command = json!({"chat": chat, "key": key, "action": {"kind": "closeMenu"}});
    app.call::<method::ChatDesktopCommandSend>(serde_json::from_value(command).unwrap())
        .await
        .map(|_| ())
}

fn escapes(work: &ScriptedConversation) -> usize {
    work.typed().iter().filter(|typed| *typed == ESC).count()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_menu_that_holds_the_leads_terminal_is_told_of_and_closed_from_the_app() {
    let mut leads = Leads::start(Setup::default()).await;
    let (goal, chat, work) = running(&mut leads).await;
    let data = leads.daemon.paths.data_dir().to_owned();
    time_lead_menus(&data, Duration::from_millis(300)).unwrap();
    let shown = leads.goal(&goal.id).await;
    assert!(shown.host.is_some(), "the app can watch its terminal");
    assert!(shown.menu_since.is_none());

    send(&leads, &chat, "m1", MESSAGE).await;
    let first = fills(&work, MESSAGE, 1).await;
    answer_fill(&work, &first[0], Some("dialog"));
    let held = leads
        .goal_event(&goal.id, |goal| goal.menu_since.is_some())
        .await;
    assert_eq!(held.host, shown.host);

    let app = app(&leads).await;
    close_menu(&app, &chat, "c1").await.unwrap();
    assert_eq!(escapes(&work), 1, "Esc alone: {:?}", work.typed());
    let freed = leads
        .goal_event(&goal.id, |goal| goal.menu_since.is_none())
        .await;
    assert!(freed.host.is_some());
    let again = fills(&work, MESSAGE, 2).await;
    answer_fill(&work, &again[1], None);
    eventually(|| async {
        work.typed()
            .last()
            .is_some_and(|typed| typed == "Type(\"\\r\")")
    })
    .await;
    // Closing again finds no menu.
    let none = close_menu(&app, &chat, "c2").await.unwrap_err();
    assert_eq!(none.code, ErrorCode::NotFound);
    assert_eq!(none.param("what"), Some("terminal menu"));
    assert_eq!(escapes(&work), 1);
    leads.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn closing_is_refused_while_a_card_or_a_question_in_the_terminal_waits() {
    let mut leads = Leads::start(Setup::default()).await;
    let (_goal, chat, work) = running(&mut leads).await;
    let app = app(&leads).await;
    work.lines([
        event(json!({ "kind": "user", "text": "Deploy it", "origin": "composer", "images": 0 })),
        event(json!({ "kind": "turn_start", "turn": "t2" })),
        json!({ "type": "permission", "id": "4", "kind": "permission", "tool": "Bash",
            "input": {}, "canRemember": false }),
    ]);
    let card = close_menu(&app, &chat, "c1").await.unwrap_err();
    assert_eq!(card.code, ErrorCode::Busy);
    assert_eq!(card.param("reason"), Some("inTerminal"));
    work.lines([
        event(json!({ "kind": "turn_end", "turn": "t2", "reason": "answer", "detail": "" })),
        event(
            json!({ "kind": "attention", "reason": "question", "message": "Which region?",
            "skipped": false }),
        ),
    ]);
    let question = close_menu(&app, &chat, "c2").await.unwrap_err();
    assert_eq!(question.code, ErrorCode::Busy);
    assert_eq!(question.param("reason"), Some("inTerminal"));
    assert_eq!(escapes(&work), 0);
    leads.stop().await;
}
