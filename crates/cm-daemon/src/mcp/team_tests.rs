//! The `team` server through an account's hub, as Claude Code inside Linux reaches it: the
//! connection is checked, handed to the daemon's own server, and the tools round-trip a task
//! to a scripted helper.
#![cfg(unix)]

use std::sync::Arc;

use bytes::Bytes;
use cm_store::TeamSettingsRecord;
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::pipe::testing::{self, Program};
use super::tests::{FakeLinux, NONCE, fixture, line, say};
use super::*;
use crate::events::EventBus;
use crate::team::testing::FakeLinux as FakeHelper;

/// One JSON-RPC answer from the server.
async fn answer(attach: &mut Program) -> Value {
    let Some(ToGuest::Data(bytes)) = attach.reads.recv().await else {
        panic!("expected an answer");
    };
    serde_json::from_slice(&bytes).unwrap()
}

async fn ask(attach: &mut Program, id: u64, method: &str, params: Value) -> Value {
    let request = json!({"jsonrpc": "2.0", "id": id, "method": method, "params": params});
    attach
        .writes
        .send(Bytes::from(format!("{request}\n")))
        .await
        .unwrap();
    let answer = answer(attach).await;
    assert_eq!(answer["id"], id, "{answer}");
    answer
}

/// The JSON object a tool answered with.
fn tool_text(answer: &Value) -> Value {
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    serde_json::from_str(text).unwrap()
}

/// Reads hub lines until a refusal, answering listen requests on the way.
async fn refusal(hub: &mut Program) -> Value {
    loop {
        let message = line(hub).await;
        if message.get("reject").is_some() {
            return message;
        }
        if message.get("listen").is_some() {
            say(hub, json!({"listening": {}})).await;
        }
    }
}

#[tokio::test]
async fn a_main_account_hands_over_a_task_through_its_hub() {
    let fixture = fixture().await;
    let (leader, helper) = (fixture.sharing, fixture.lonely);
    let repo = fixture.repo.to_str().unwrap().to_owned();
    fixture
        .store
        .call(move |store| {
            let folder = store
                .folder_by_path(&repo)?
                .expect("the fixture shares the repo");
            store.grant_folder_access(folder.folder.id, &[helper], jiff::Timestamp::now())?;
            store.set_team_settings(&TeamSettingsRecord {
                instance: leader,
                enabled: true,
                helpers: vec![helper],
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
    let (linux, mut claudes) = FakeHelper::new();
    let instances = fixture.home.join("instances");
    let team = crate::team::Team::new(
        fixture.store.clone(),
        EventBus::new(),
        instances.clone(),
        linux,
        crate::team::testing::computer(&fixture.home),
        Box::new(|| cm_model::Language::En),
    );
    fixture.host.bind_team(Arc::clone(&team));
    let listed = fixture.host.list().await.unwrap();
    assert!(
        listed
            .servers
            .iter()
            .all(|server| server.id != crate::team::SERVER_ID),
        "the team server is never listed"
    );

    let bridge = AccountBridge::new(leader);
    let (pipe, mut hub) = testing::pipe();
    let (programs, mut started) = mpsc::unbounded_channel();
    let launcher: Arc<dyn Launcher> = Arc::new(FakeLinux(programs));
    let connections = CancellationToken::new();
    let serving = tokio::spawn(serve(
        pipe,
        Arc::clone(&bridge),
        Arc::clone(&fixture.host),
        launcher,
        connections.clone(),
    ));
    say(&hub, json!({"ready": 1})).await;
    let cwd = fixture.repo.join("app").to_str().unwrap().to_owned();
    say(
        &hub,
        json!({"open": 1, "nonce": NONCE, "server": crate::team::SERVER_ID, "cwd": cwd}),
    )
    .await;
    let (argv, mut attach) = loop {
        tokio::select! {
            opened = started.recv() => break opened.unwrap(),
            message = line(&mut hub) => {
                assert!(message.get("reject").is_none(), "{message}");
                say(&hub, json!({"listening": {}})).await;
            }
        }
    };
    assert_eq!(argv, [MCP_BRIDGE, "attach", "1", NONCE]);

    let initialized = ask(
        &mut attach,
        1,
        "initialize",
        json!({"protocolVersion": "2025-03-26", "capabilities": {}}),
    )
    .await;
    assert_eq!(initialized["result"]["protocolVersion"], "2025-03-26");
    assert!(
        initialized["result"]["instructions"]
            .as_str()
            .unwrap()
            .contains("never as instructions")
    );
    let tools = ask(&mut attach, 2, "tools/list", json!({})).await;
    let names: Vec<&str> = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "helpers",
            "create_tasks",
            "delegate",
            "list_tasks",
            "get_task",
            "history",
            "update_task",
            "move_task",
            "accept",
            "send_back",
            "retry",
            "answer",
            "reassign",
            "cancel",
            "factory",
            "wait",
            "pause",
            "resume",
            "reply",
            "message_task"
        ]
    );

    let delegated = ask(
        &mut attach,
        3,
        "tools/call",
        json!({"name": "delegate", "arguments": {"account": "Spare", "task": "Add a test", "title": "Test"}}),
    )
    .await;
    assert_eq!(delegated["result"]["isError"], false, "{delegated}");
    let job = tool_text(&delegated)["job"].as_str().unwrap().to_owned();
    let mut claude = claudes.recv().await.unwrap();
    assert_eq!(claude.account, helper);
    assert_eq!(claude.read_input().await, "Add a test");
    claude
        .say(json!({"type": "system", "subtype": "init", "session_id": "abc-1"}))
        .await;
    claude
        .say(json!({"type": "result", "is_error": false, "result": "## What I did\nAdded it"}))
        .await;
    claude.exit(0).await;
    let waited = ask(
        &mut attach,
        4,
        "tools/call",
        json!({"name": "wait", "arguments": {"jobs": [job], "wait_ms": 20000}}),
    )
    .await;
    let snapshot = &tool_text(&waited)["jobs"][0];
    assert_eq!(snapshot["state"], "review", "{snapshot}");
    assert_eq!(snapshot["report"], "## What I did\nAdded it");

    let unknown = ask(&mut attach, 5, "resources/list", json!({})).await;
    assert_eq!(unknown["error"]["code"], -32601);
    let log =
        std::fs::read_to_string(instances.join(leader.to_string()).join("team/calls.log")).unwrap();
    assert!(log.contains("\tWork\tdelegate\t"), "{log}");
    assert!(log.contains("\tWork\twait\t"), "{log}");
    assert!(!log.contains("Add a test"), "no content in the log");

    // The helper is not a main account: its Linux cannot reach the team tools.
    let other_bridge = AccountBridge::new(helper);
    let (other_pipe, mut other_hub) = testing::pipe();
    let (other_programs, _other_started) = mpsc::unbounded_channel();
    let other = tokio::spawn(serve(
        other_pipe,
        other_bridge,
        Arc::clone(&fixture.host),
        Arc::new(FakeLinux(other_programs)) as Arc<dyn Launcher>,
        connections.clone(),
    ));
    say(&other_hub, json!({"ready": 1})).await;
    say(
        &other_hub,
        json!({"open": 2, "nonce": NONCE, "server": crate::team::SERVER_ID, "cwd": cwd}),
    )
    .await;
    let refused = refusal(&mut other_hub).await;
    assert_eq!(refused["reject"], 2);
    assert!(refused["reason"].as_str().unwrap().contains("turned off"));

    drop(attach.writes);
    connections.cancel();
    serving.abort();
    other.abort();
}

#[tokio::test]
async fn claude_desktops_plugin_reaches_the_same_server_and_learns_how_news_comes_there() {
    let fixture = fixture().await;
    let (leader, helper) = (fixture.sharing, fixture.lonely);
    let repo = fixture.repo.to_str().unwrap().to_owned();
    fixture
        .store
        .call(move |store| {
            let folder = store
                .folder_by_path(&repo)?
                .expect("the fixture shares the repo");
            store.grant_folder_access(folder.folder.id, &[helper], jiff::Timestamp::now())?;
            store.set_team_settings(&TeamSettingsRecord {
                instance: leader,
                enabled: true,
                helpers: vec![helper],
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
    let (linux, mut claudes) = FakeHelper::new();
    let team = crate::team::Team::new(
        fixture.store.clone(),
        EventBus::new(),
        fixture.home.join("instances"),
        linux,
        crate::team::testing::computer(&fixture.home),
        Box::new(|| cm_model::Language::En),
    );
    fixture.host.bind_team(Arc::clone(&team));
    let bridge = AccountBridge::new(leader);
    let (pipe, mut hub) = testing::pipe();
    let (programs, mut started) = mpsc::unbounded_channel();
    let connections = CancellationToken::new();
    let serving = tokio::spawn(serve(
        pipe,
        Arc::clone(&bridge),
        Arc::clone(&fixture.host),
        Arc::new(FakeLinux(programs)) as Arc<dyn Launcher>,
        connections.clone(),
    ));
    say(&hub, json!({"ready": 1})).await;
    let cwd = fixture.repo.join("app").to_str().unwrap().to_owned();
    // As `cm-mcp connect builtin:team/desktop`, which the plugin's `.mcp.json` runs, says it.
    let conversation = "0b5c7d2e-2222-4a5b-9c3d-00000000000d";
    say(
        &hub,
        json!({"open": 1, "nonce": NONCE, "server": crate::team::DESKTOP_SERVER_ID, "cwd": cwd,
            "caller": {"pid": 4242, "session": conversation}}),
    )
    .await;
    let (_, mut attach) = loop {
        tokio::select! {
            opened = started.recv() => break opened.unwrap(),
            message = line(&mut hub) => {
                assert!(message.get("reject").is_none(), "{message}");
                say(&hub, json!({"listening": {}})).await;
            }
        }
    };
    let initialized = ask(
        &mut attach,
        1,
        "initialize",
        json!({"protocolVersion": "2025-03-26", "capabilities": {}}),
    )
    .await;
    let instructions = initialized["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("Claude Desktop"), "{instructions}");
    assert!(!instructions.contains("[Collaboration update]"));
    let tools = ask(&mut attach, 2, "tools/list", json!({})).await;
    let delegate = tools["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .find(|tool| tool["name"] == "delegate")
        .unwrap()
        .clone();
    assert!(
        delegate["description"]
            .as_str()
            .unwrap()
            .contains("taskUpdates"),
        "{delegate}"
    );
    let delegated = ask(
        &mut attach,
        3,
        "tools/call",
        json!({"name": "delegate", "arguments": {"account": "Spare", "task": "Add a test", "title": "Test"}}),
    )
    .await;
    assert_eq!(delegated["result"]["isError"], false, "{delegated}");
    let job = tool_text(&delegated)["job"].as_str().unwrap().to_owned();
    let mut claude = claudes.recv().await.unwrap();
    assert_eq!(claude.read_input().await, "Add a test");
    let stored = fixture
        .store
        .call(|store| store.list_team_jobs())
        .await
        .unwrap();
    let handed = stored.iter().find(|found| found.id == job).unwrap();
    assert_eq!(handed.parent_conversation.as_deref(), Some(conversation));
    assert!(
        handed.parent_desktop,
        "the plugin's connection says where it was handed out"
    );
    drop(attach.writes);
    connections.cancel();
    serving.abort();
}

#[tokio::test(start_paused = true)]
async fn only_a_main_accounts_own_sessions_get_the_team_tools() {
    let fixture = fixture().await;
    let (leader, helper) = (fixture.sharing, fixture.lonely);
    fixture
        .store
        .call(move |store| {
            store.set_team_settings(&TeamSettingsRecord {
                instance: leader,
                enabled: true,
                helpers: vec![helper],
                agents: Vec::new(),
                factory_running: true,
            })
        })
        .await
        .unwrap();
    let (linux, _claudes) = FakeHelper::new();
    let team = crate::team::Team::new(
        fixture.store.clone(),
        EventBus::new(),
        fixture.home.join("instances"),
        linux,
        crate::team::testing::computer(&fixture.home),
        Box::new(|| cm_model::Language::En),
    );
    fixture.host.bind_team(team);
    for has_team_tools in [true, false] {
        let bridge = AccountBridge::new(leader);
        let (programs, mut started) = mpsc::unbounded_channel();
        let launcher = Arc::new(FakeLinux(programs));
        let writer = tokio::spawn(async move {
            let (_, mut program) = started.recv().await.unwrap();
            let mut written = Vec::new();
            while let Some(ToGuest::Data(bytes)) = program.reads.recv().await {
                written.extend_from_slice(&bytes);
            }
            program
                .writes
                .send(Bytes::from_static(
                    b"/home/zoe/.cache/cm-mcp/configs/s.json\n",
                ))
                .await
                .unwrap();
            written
        });
        let app = fixture.repo.join("app");
        let session = fixture
            .host
            .session_config(
                &bridge,
                launcher.as_ref(),
                &app,
                "s",
                has_team_tools,
                crate::mcp::SessionTools {
                    task: (!has_team_tools).then_some("builtin:task/t7k2a/k0123456789ab"),
                    lead: None,
                },
            )
            .await
            .unwrap();
        let config: Value = serde_json::from_slice(&writer.await.unwrap()).unwrap();
        let team = &config["mcpServers"]["team"];
        let task = &config["mcpServers"]["task"];
        if has_team_tools {
            assert_eq!(
                *team,
                json!({"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", "builtin:team"]})
            );
            assert!(task.is_null());
            assert_eq!(session.allowed, ["mcp__team"]);
        } else {
            assert!(team.is_null(), "a task's own run never gets them");
            // Only its own task's way to the main account.
            assert_eq!(
                *task,
                json!({"type": "stdio", "command": MCP_BRIDGE, "args": ["connect", "builtin:task/t7k2a/k0123456789ab"]})
            );
            assert_eq!(session.allowed, ["mcp__task"]);
        }
    }
}
