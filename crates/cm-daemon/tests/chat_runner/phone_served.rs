//! What a viewer without `terminal` (a phone, or a client that is not the app) is not given,
//! through the chat service on the daemon's runner: a message's `ref`, a tool call's input and
//! output, what Claude thought, as it streams too; while the app's window gets all of it. And
//! where the conversation stands now, as this computer's remote control reads it.

use cm_client::ChatWatchItem;
use cm_daemon::testing::{ChatWatchProbe, chat_now, watch_chat_as_phone};
use cm_proto::chat::{ChatItemsQuery, ItemTextQuery, PermissionModeId};
use cm_proto::{ErrorCode, ViewerPlace, method};
use serde_json::{Value, json};

use crate::served::{Served, has, next, until};
use crate::support::{SESSION, WAIT, event};

const REF: &str = "00000000-0000-4000-8000-000000000042";

fn turn(session: &str) -> Vec<Value> {
    vec![
        event(json!({"kind": "turn_start", "turn": "t1", "session": session})),
        event(json!({"kind": "user", "text": "go", "origin": "composer", "images": 0})),
        event(json!({"kind": "user_ref", "ref": REF, "text": "go"})),
        event(json!({"kind": "thinking", "turn": "t1", "block": "th1", "text": "secret "})),
        event(json!({"kind": "thinking", "turn": "t1", "block": "th1", "text": "zebra"})),
        event(
            json!({"kind": "tool_start", "id": "toolu_1", "tool": "Bash",
            "input": {"command": "cat notes.txt"}, "agent": null}),
        ),
        event(
            json!({"kind": "tool_end", "id": "toolu_1", "isError": false, "text": "the notes",
            "agent": null, "task": null, "worktree": null}),
        ),
        event(json!({"kind": "text", "turn": "t1", "block": "b1", "text": "Done.\nAll set."})),
        json!({"type": "permission", "id": "p1", "kind": "permission", "tool": "Bash",
            "input": {"command": "rm -rf build"}, "canRemember": false}),
    ]
}

/// The phone's frames until one holds the card, all as JSON text.
async fn phone_until_card(phone: &mut ChatWatchProbe) -> String {
    let mut seen = phone.opened().to_string();
    let deadline = tokio::time::Instant::now() + WAIT;
    while !seen.contains("\"kind\":\"card\"") {
        let frame = tokio::time::timeout_at(deadline, phone.next())
            .await
            .expect("the card in time")
            .expect("the watch goes on");
        seen.push_str(&frame.to_string());
    }
    seen
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_viewer_without_terminal_gets_no_ref_no_tool_input_and_no_thinking() {
    let served = Served::start().await;
    let (host, started) = served
        .start_chat(json!({"resume": {"session": SESSION, "isFork": false}}))
        .await;
    served.hello(&host, 1, SESSION).await;
    let mut tab = served.watch(&started.chat, "main", ViewerPlace::Tab).await;
    next(&mut tab).await;
    let data = served.run.daemon.paths.data_dir();
    let mut phone = watch_chat_as_phone(data, "p1", started.chat.clone())
        .await
        .unwrap()
        .unwrap();
    served.run.say(&host, &turn(SESSION));

    let items = until(&mut tab, |item| {
        has(item, |event| event["item"]["body"]["kind"] == "card")
    })
    .await;
    let desktop: String = items
        .iter()
        .filter_map(|item| match item {
            ChatWatchItem::Events(batch) => Some(serde_json::to_string(batch).unwrap()),
            _ => None,
        })
        .collect();
    let input = r#""input":{"command":"cat notes.txt"}"#;
    for shown in [REF, input, "the notes", "secret ", "zebra"] {
        assert!(desktop.contains(shown), "the app gets {shown:?}");
    }
    let away = phone_until_card(&mut phone).await;
    for hidden in [REF, input, "the notes", "secret ", "zebra"] {
        assert!(!away.contains(hidden), "a phone gets {hidden:?}: {away}");
    }
    // The one-line target stays for the summary, and the card says what it approves.
    for shown in ["All set.", "rm -rf build", r#""target":"cat notes.txt""#] {
        assert!(away.contains(shown), "a phone still gets {shown:?}");
    }

    // A page and a text read by a client that is not the app: the same rules.
    let cursor = format!("o{}", u64::MAX);
    let query = ChatItemsQuery {
        chat: started.chat.clone(),
        cursor,
        limit: None,
    };
    let page = served
        .run
        .client
        .call::<method::ChatItems>(query.clone())
        .await
        .unwrap();
    // The items: the cursor into the record names a message, as the record's own items do.
    let page_text = serde_json::to_string(&page.items).unwrap();
    assert!(page_text.contains("toolu_1") && !page_text.contains(input));
    assert!(!page_text.contains(REF));
    let full = served.app.call::<method::ChatItems>(query).await.unwrap();
    assert!(serde_json::to_string(&full.items).unwrap().contains(REF));
    let tool = page
        .items
        .iter()
        .find(|item| serde_json::to_value(&item.body).unwrap()["kind"] == "tool")
        .unwrap()
        .id
        .clone();
    let text_of = |item: String| ItemTextQuery {
        chat: started.chat.clone(),
        item,
        offset: 0,
    };
    let refused = served
        .run
        .client
        .call::<method::ChatItemText>(text_of(tool.clone()))
        .await
        .unwrap_err();
    assert_eq!(refused.code, ErrorCode::NotFound);
    let output = served
        .app
        .call::<method::ChatItemText>(text_of(tool))
        .await
        .unwrap();
    assert_eq!(output.text, "the notes");

    // Where it stands now, for the computer's remote control.
    let now = chat_now(data, &started.chat).await.unwrap().unwrap();
    assert_eq!(now.chat, started.chat);
    assert_eq!(now.cards.len(), 1, "{:?}", now.cards);
    assert_eq!(now.last_line.as_deref(), Some("All set."));
    assert_eq!(now.model.as_deref(), Some("claude-opus-5-5"));
    assert!(matches!(now.mode, None | Some(PermissionModeId::Default)));
    assert!(now.is_watched);
    served.stop().await;
}
