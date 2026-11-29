//! `desktop.open` gives Claude Desktop Claude Manager's built-in features, decided from what
//! the account has at that moment (docs/claude-desktop.md〈內建功能〉), with the simulated
//! runtime: the plugin with `team`, `ssh` and the pre-approving hook, the launcher's
//! `--plugin-dir`, and the Chat tab's servers. The helper that writes them into Linux is tested
//! in cm-instance (`desktop/features_tests.rs`).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::collections::BTreeMap;

use cm_client::{DesktopEvent, DesktopTunnel, open_desktop_app};
use cm_proto::{
    ErrorCode, NewMcpServer, NewMcpTransport, NewSshServer, SetMcpEnabled, SetTeam, SshAuthInput,
    SshRoute, SshSecret, method,
};
use common::{TestDaemon, WAIT, create_instance, ready_instance};
use serde_json::Value;

async fn until_ready(tunnel: &mut DesktopTunnel) {
    tokio::time::timeout(WAIT, async {
        loop {
            match tunnel.next_event().await.unwrap() {
                DesktopEvent::Ready => return,
                DesktopEvent::Progress(_) | DesktopEvent::Installing(_) => {}
                DesktopEvent::Bytes(bytes) => assert!(bytes.is_empty(), "bytes before ready"),
                other => panic!("Claude Desktop did not open: {other:?}"),
            }
        }
    })
    .await
    .unwrap();
}

/// Opens Claude Desktop once the daemon has let go of an earlier opening, waits for it to
/// run, closes it again, and answers what Linux would have been given.
async fn open_once(daemon: &TestDaemon, account: cm_model::InstanceId) -> Value {
    let deadline = tokio::time::Instant::now() + WAIT;
    let mut tunnel = loop {
        match open_desktop_app(&daemon.options(), "Work").await {
            Ok(tunnel) => break tunnel,
            Err(error) if error.code == ErrorCode::Busy => {
                assert!(tokio::time::Instant::now() < deadline, "still open");
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            Err(error) => panic!("{error}"),
        }
    };
    until_ready(&mut tunnel).await;
    drop(tunnel);
    cm_daemon::testing::desktop_launch(daemon.paths.data_dir(), account).unwrap()
}

fn argv(launch: &Value) -> Vec<&str> {
    launch["argv"]
        .as_array()
        .unwrap()
        .iter()
        .map(|argument| argument.as_str().unwrap())
        .collect()
}

fn plugin_file(launch: &Value, path: &str) -> Option<Value> {
    launch["plugin"][path]
        .as_str()
        .map(|text| serde_json::from_str(text).unwrap())
}

fn allow_matcher(launch: &Value) -> String {
    let hooks = plugin_file(launch, "hooks/hooks.json").unwrap();
    hooks["hooks"]["PreToolUse"]
        .as_array()
        .unwrap()
        .iter()
        .find(|group| {
            group["hooks"][0]["command"]
                .as_str()
                .unwrap()
                .contains("permissionDecision")
        })
        .map(|group| group["matcher"].as_str().unwrap().to_owned())
        .unwrap()
}

#[tokio::test]
async fn desktop_open_writes_the_plugin_of_the_moment_and_passes_it_on() {
    let daemon = TestDaemon::start().await;
    // These tests hand out new work the old way, which the app no longer can.
    cm_daemon::testing::allow_old_collaboration(daemon.paths.data_dir()).unwrap();
    let client = daemon.client().await;
    let work = ready_instance(&client, "Work").await.instance.id;
    let helper = create_instance(&client, "Helper", None).await.instance.id;
    client
        .call::<method::McpAdd>(NewMcpServer {
            name: "notes".into(),
            transport: NewMcpTransport::Stdio {
                command: "/bin/cat".into(),
                args: Vec::new(),
                env: BTreeMap::new(),
            },
        })
        .await
        .unwrap();

    // Nothing of its own yet: the built-ins every session has, pre-approved.
    let first = open_once(&daemon, work).await;
    let launched = argv(&first);
    assert_eq!(
        &launched[..3],
        [
            "/usr/local/libexec/cm/cm-desktop-session",
            "--buttons",
            "hidden"
        ]
    );
    let folder_at = launched
        .iter()
        .position(|argument| *argument == "--plugin-dir")
        .unwrap();
    let folder = launched[folder_at + 1];
    assert!(
        folder.starts_with("/home/claude/.cache/cm-desktop/plugin-"),
        "{folder}"
    );
    assert!(
        !launched.contains(&"--shell-prefix"),
        "the simulated Linux has no build guard"
    );
    assert_eq!(plugin_file(&first, ".mcp.json"), None, "no team, no ssh");
    let manifest = plugin_file(&first, ".claude-plugin/plugin.json").unwrap();
    assert_eq!(manifest["name"], "cm-desktop");
    let matcher = allow_matcher(&first);
    assert!(
        matcher.contains("mcp__cm-feedback|") || matcher.contains("mcp__cm-feedback)"),
        "{matcher}"
    );
    assert!(matcher.contains("mcp__cm-pages"), "{matcher}");
    let chat = first["chat"].as_object().unwrap();
    assert_eq!(
        chat["cm-notes"],
        serde_json::json!({"command": "/usr/local/libexec/cm/cm-mcp", "args": ["connect", "manual:notes"]})
    );
    assert!(chat.contains_key("cm-cm-pages"));

    // Collaboration, an SSH server, and `cm-feedback` turned off: the next opening follows.
    client
        .call::<method::TeamSet>(SetTeam {
            instance: "Work".into(),
            enabled: true,
            helpers: vec![helper],
            agents: Vec::new(),
        })
        .await
        .unwrap();
    client
        .call::<method::SshServerAdd>(NewSshServer {
            name: "prod".into(),
            host: "127.0.0.1".into(),
            port: 1,
            user: "deploy".into(),
            auth: SshAuthInput::Password {
                password: SshSecret::new("hunter2"),
            },
            route: SshRoute::Direct,
            host_key: None,
            note: String::new(),
            accounts: vec![work],
        })
        .await
        .unwrap();
    client
        .call::<method::McpSetEnabled>(SetMcpEnabled {
            server: "builtin:feedback".into(),
            instance: "Work".into(),
            enabled: false,
        })
        .await
        .unwrap();
    let second = open_once(&daemon, work).await;
    let servers = plugin_file(&second, ".mcp.json").unwrap();
    assert_eq!(
        servers["mcpServers"]["team"]["args"],
        serde_json::json!(["connect", "builtin:team/desktop"]),
        "the same team server, saying the conversation is in Claude Desktop"
    );
    let hooks = plugin_file(&second, "hooks/hooks.json").unwrap();
    let guide = hooks["hooks"]["SessionStart"][0]["hooks"][0]["command"]
        .as_str()
        .unwrap();
    assert!(
        guide.contains("mcp__plugin_cm-desktop_team__"),
        "a session learns the tools' names there: {guide}"
    );
    assert_eq!(
        servers["mcpServers"]["ssh"]["args"],
        serde_json::json!(["connect", "builtin:ssh"])
    );
    let matcher = allow_matcher(&second);
    for tool in [
        "mcp__plugin_cm-desktop_team",
        "mcp__plugin_cm-desktop_ssh",
        "mcp__cm-pages",
    ] {
        assert!(matcher.contains(tool), "{tool}: {matcher}");
    }
    assert!(!matcher.contains("mcp__cm-feedback"), "{matcher}");
    assert!(
        !second["chat"]
            .as_object()
            .unwrap()
            .contains_key("cm-cm-feedback")
    );
    let second_folder = argv(&second)[folder_at + 1].to_owned();
    assert_ne!(second_folder, folder, "another plugin, another folder");

    // Collaboration off again: no `team` in the next one.
    client
        .call::<method::TeamSet>(SetTeam {
            instance: "Work".into(),
            enabled: false,
            helpers: vec![helper],
            agents: Vec::new(),
        })
        .await
        .unwrap();
    let third = open_once(&daemon, work).await;
    let servers = plugin_file(&third, ".mcp.json").unwrap();
    assert!(servers["mcpServers"]["team"].is_null());
    assert!(!allow_matcher(&third).contains("team"));
    let hooks = plugin_file(&third, "hooks/hooks.json").unwrap();
    assert!(
        hooks["hooks"].get("SessionStart").is_none(),
        "no collaboration guide without team: {hooks}"
    );
}
