//! `cm plugins mcp`: the MCP handshake, the tools it always lists, and the sentence a call
//! answers while they can't be used, against the in-process daemon and the stand-in for the
//! account server.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use assert_cmd::Command;
use cm_daemon::auth::fake::{FakeAccountServer, TURNSTILE_TOKEN};
use cm_daemon::{Endpoints, Membership};
use cm_proto::method;
use cm_proto::{AuthPurpose, DevAccess, SendAuthCode, SignIn};
use common::{TestDaemon, cm_binary, output};
use serde_json::{Value, json};

const STEP: Duration = Duration::from_millis(5);
const EMAIL: &str = "zoe@example.com";

/// Claude Code's side: the handshake, the list, and one call.
fn conversation() -> Vec<Value> {
    vec![
        json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {},
            "clientInfo": {"name": "claude-code", "version": "2"},
        }}),
        json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
        json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
        json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {
            "name": "dev_plugin_load", "arguments": {"folder": "/Users/me/code/weather-helper"},
        }}),
        json!({"jsonrpc": "2.0", "id": 4, "method": "ping"}),
    ]
}

/// What `command` writes for [`conversation`]: one JSON-RPC message a line and nothing else.
async fn replies(mut command: Command) -> Vec<Value> {
    let input: String = conversation()
        .iter()
        .map(|message| format!("{message}\n"))
        .collect();
    command.args(["plugins", "mcp"]).write_stdin(input);
    let output = output(command).await;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|_| panic!("not JSON-RPC: {line}")))
        .collect()
}

fn reply(replies: &[Value], id: u64) -> &Value {
    replies
        .iter()
        .find(|reply| reply["id"] == id)
        .unwrap_or_else(|| panic!("no reply {id} in {replies:?}"))
}

/// The refusal the call got, after checking the rest of the conversation.
fn refusal(replies: &[Value]) -> (String, String) {
    assert_eq!(replies.len(), 4, "{replies:?}");
    let initialized = &reply(replies, 1)["result"];
    assert_eq!(initialized["serverInfo"]["name"], "cm-plugins");
    assert_eq!(initialized["protocolVersion"], "2025-06-18");
    let names: Vec<&str> = reply(replies, 2)["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "dev_plugin_load",
            "dev_plugin_reload",
            "dev_plugin_stop",
            "dev_plugin_start",
            "dev_plugin_logs",
            "dev_plugin_unload",
        ]
    );
    assert_eq!(reply(replies, 4)["result"], json!({}));
    let call = &reply(replies, 3)["result"];
    assert_eq!(call["isError"], true, "{call}");
    let text: Value = serde_json::from_str(call["content"][0]["text"].as_str().unwrap()).unwrap();
    assert_eq!(text, call["structuredContent"]);
    let error = &call["structuredContent"]["error"];
    (
        error["code"].as_str().unwrap().to_owned(),
        error["message"].as_str().unwrap().to_owned(),
    )
}

/// Waits until developer mode has heard what the store says of the person.
async fn settled(daemon: &TestDaemon, wanted: DevAccess) {
    let client = daemon.client().await;
    for _ in 0..500 {
        let status = client.call::<method::PluginDevStatus>(()).await.unwrap();
        if status.access == wanted {
            return;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    panic!("developer mode never got to {wanted:?}");
}

async fn signed_in(developer: bool) -> (FakeAccountServer, TestDaemon) {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    if developer {
        server.make_developer(EMAIL, "Sky Studio");
    }
    let daemon = TestDaemon::with_endpoints(
        STEP,
        Endpoints {
            membership: Membership::Server(server.config()),
            ..Endpoints::unchecked()
        },
    )
    .await;
    let client = daemon.client().await;
    client
        .call::<method::AuthSendCode>(SendAuthCode {
            email: EMAIL.into(),
            purpose: AuthPurpose::Login,
            turnstile_token: TURNSTILE_TOKEN.into(),
        })
        .await
        .unwrap();
    client
        .call::<method::AuthLogin>(SignIn {
            email: EMAIL.into(),
            code: server.code_for(EMAIL).unwrap(),
        })
        .await
        .unwrap();
    (server, daemon)
}

#[tokio::test]
async fn nobody_signed_in() {
    let daemon = TestDaemon::start(STEP).await;
    settled(&daemon, DevAccess::SignedOut).await;
    let (code, message) = refusal(&replies(daemon.cm(&daemon.home())).await);
    assert_eq!(code, "auth_required");
    assert!(message.contains("signed in"), "{message}");
    daemon.stop().await;
}

#[tokio::test]
async fn a_member_who_is_no_developer() {
    let (_server, daemon) = signed_in(false).await;
    settled(&daemon, DevAccess::NotDeveloper).await;
    let (code, message) = refusal(&replies(daemon.cm(&daemon.home())).await);
    assert_eq!(code, "not_developer");
    assert!(message.contains("Settings › Developer"), "{message}");
    daemon.stop().await;
}

#[tokio::test]
async fn a_developer_with_developer_mode_off() {
    let (_server, daemon) = signed_in(true).await;
    settled(&daemon, DevAccess::Developer).await;
    let (code, message) = refusal(&replies(daemon.cm(&daemon.home())).await);
    assert_eq!(code, "developer_mode_off");
    assert!(message.contains("never Claude"), "{message}");
    daemon.stop().await;
}

#[tokio::test]
async fn claude_manager_not_running() {
    let dir = tempfile::tempdir().unwrap();
    let mut command = Command::new(cm_binary());
    command.current_dir(dir.path()).envs([
        ("CM_HOME", dir.path().join("data").display().to_string()),
        ("CM_USER_HOME", dir.path().display().to_string()),
        ("CM_PROFILE", "dev".to_owned()),
        ("CM_DAEMON_BIN", "/nonexistent/cm-daemon".to_owned()),
    ]);
    let (code, message) = refusal(&replies(command).await);
    assert_eq!(code, "not_running");
    assert!(message.contains("not running"), "{message}");
}
