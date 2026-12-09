//! A phone's settings beside the model, the whole way (`remote.md`, 第二期契約, `chat.setting`):
//! reconnecting an MCP server the panel lists reaches the conversation's bridge, and what Claude
//! Code then did comes back in the panel's `outcomes` under the phone's key; one the panel does
//! not list is refused before the bridge hears of it. The log says what the phone did.

use cm_proto::{RemoteAction, RemoteActivityQuery, RemoteOutcome, method};
use cm_remote::api::ApiError;
use serde_json::{Value, json};

use crate::real_plugin::allow_full_access;
use crate::setup::{Computer, PhoneLink};
use crate::support::{SESSION, commands_until, event};

/// The panel as the phone reads it, once `enough` takes it: read again as it changes.
async fn panel_until(
    phone: &mut PhoneLink,
    chat: &Value,
    subscription: u64,
    enough: impl Fn(&Value) -> bool,
) -> Value {
    loop {
        let panel = phone
            .call("chat.panel", json!({"chat": chat}))
            .await
            .unwrap();
        if enough(&panel) {
            return panel;
        }
        phone.next_event(subscription).await;
    }
}

fn outcome_of<'a>(panel: &'a Value, key: &str) -> Option<&'a Value> {
    panel["outcomes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|outcome| outcome["key"] == key)
}

fn reconnect(chat: &Value, key: &str, server: &str) -> Value {
    json!({"chat": chat, "key": key, "action": {"kind": "reconnectMcp", "server": server}})
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_phone_reconnects_a_listed_mcp_server_and_reads_what_claude_code_did() {
    let mut computer = Computer::start().await;
    let mut phone = computer.pair().await;
    allow_full_access(&computer, &phone).await;
    let resume = json!({"resume": {"session": SESSION, "isFork": false}});
    let (host, started) = computer.served.start_chat(resume).await;
    computer.served.hello(&host, 1, SESSION).await;
    let chat = serde_json::to_value(&started.chat).unwrap();
    let watching = phone
        .call("chat.watchPanel", json!({"chat": chat}))
        .await
        .unwrap();
    let stream = watching["subscription"].as_u64().unwrap();
    computer.served.run.say(
        &host,
        &[event(
            json!({"kind": "mcp", "servers": [{"name": "github", "status": "failed",
            "source": "user", "tools": null, "error": "Gone."}]}),
        )],
    );
    panel_until(&mut phone, &chat, stream, |panel| {
        panel["mcpServers"][0]["name"] == "github"
    })
    .await;

    phone
        .call("chat.setting", reconnect(&chat, "m1", "github"))
        .await
        .unwrap();
    phone
        .call("chat.setting", reconnect(&chat, "m1", "github"))
        .await
        .unwrap();
    let bridge = computer.served.run.bridge(&host);
    let asked = commands_until(&bridge, |command| command["type"] == "reconnect_mcp").await;
    let asked: Vec<&Value> = asked
        .iter()
        .filter(|command| command["type"] == "reconnect_mcp")
        .collect();
    assert_eq!(asked[0]["server"], "github");
    computer.served.run.say(
        &host,
        &[event(
            json!({"kind": "mcp_reconnect", "requestId": asked[0]["requestId"],
            "server": "github", "text": "Reconnected to github."}),
        )],
    );
    let panel = panel_until(&mut phone, &chat, stream, |panel| {
        outcome_of(panel, "m1").is_some()
    })
    .await;
    assert_eq!(
        outcome_of(&panel, "m1").unwrap()["result"],
        "done",
        "{panel}"
    );

    // A server the panel does not list never reaches the bridge.
    assert_eq!(
        phone
            .call("chat.setting", reconnect(&chat, "m2", "other"))
            .await,
        Err(ApiError::Unsupported {
            what: "server".to_owned()
        })
    );
    let commands = commands_until(&bridge, |_| true).await;
    let reconnects = commands
        .iter()
        .filter(|command| command["type"] == "reconnect_mcp")
        .count();
    assert_eq!(reconnects, 1, "one reconnect for one key: {commands:?}");

    let activity = computer
        .served
        .app
        .call::<method::RemoteActivityList>(RemoteActivityQuery {
            phone: phone.id.clone(),
            limit: None,
        })
        .await
        .unwrap();
    let settings: Vec<RemoteOutcome> = activity
        .iter()
        .filter(|entry| entry.action == RemoteAction::Setting)
        .map(|entry| entry.outcome)
        .collect();
    assert!(
        settings.contains(&RemoteOutcome::Succeeded) && settings.contains(&RemoteOutcome::Refused),
        "{activity:?}"
    );
    computer.served.stop().await;
}
