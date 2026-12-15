//! `cm-plugins` in an account's conversation, end to end against the in-process stand-in for
//! the account server: a member who is no developer sees the two tools for applying where the
//! store is open to them, and nothing where it is not; once the store makes them a developer,
//! whether they applied there or in Settings › Developer, the open conversation is told to list
//! the tools again and gets the developer's, with no restart; signing out takes them away. The
//! server is opened through `cm_daemon::testing` as the hub opens it; every tool is covered by
//! `src/mcp/builtin_developer/tests.rs`.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::Client;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_daemon::testing::LeadConnection;
use cm_proto::{DevAccess, DeveloperApplicationStatus, method};
use common::membership::{self, EMAIL};
use common::{TestDaemon, eventually, fast_timing, ready_instance};
use serde_json::{Value, json};

const LISTED_AGAIN: &str = "notifications/tools/list_changed";
const MEMBER_TOOLS: [&str; 2] = ["developer_apply", "developer_application"];

fn code(answer: &Value) -> &Value {
    &answer["structuredContent"]["error"]["code"]
}

/// A signed-in member with an account, once developer mode and the store have had their say,
/// and a conversation of that account.
async fn member(server: &FakeAccountServer) -> (TestDaemon, Client, LeadConnection) {
    server.create_user(EMAIL);
    let daemon = membership::daemon(server, fast_timing()).await;
    let client = daemon.client().await;
    membership::sign_in(&client, server, EMAIL).await;
    let account = ready_instance(&client, "Work").await.instance.id;
    eventually(|| async {
        let status = client.call::<method::PluginDevStatus>(()).await.unwrap();
        status.access == DevAccess::NotDeveloper
    })
    .await;
    let tools =
        cm_daemon::testing::developer_tools(daemon.paths.data_dir(), account, "/home/claude")
            .await
            .expect("the daemon")
            .expect("the server opens");
    (daemon, client, tools)
}

/// The store's answer as `store.status` gives it, once the daemon has asked.
async fn store_is_open(client: &Client, open: bool) {
    eventually(|| async {
        client
            .call::<method::StoreStatusGet>(())
            .await
            .unwrap()
            .open
            == open
    })
    .await;
}

async fn developer_tools_listed(tools: &mut LeadConnection) {
    let names = tools.tool_names().await.unwrap();
    assert_eq!(names.len(), 22, "{names:?}");
    for name in [
        "developer_me",
        "plugin_submit",
        "developer_keys",
        "dev_plugin_load",
    ] {
        assert!(names.iter().any(|listed| listed == name), "{name}");
    }
    assert!(!names.iter().any(|listed| listed == "developer_apply"));
}

#[tokio::test]
async fn a_member_the_store_is_closed_to_sees_nothing() {
    let server = FakeAccountServer::start().await;
    let (daemon, client, mut tools) = member(&server).await;
    store_is_open(&client, false).await;
    assert_eq!(tools.tool_names().await.unwrap(), Vec::<String>::new());
    let refused = tools
        .call(
            "developer_apply",
            json!({"displayName": "Sky", "contact": EMAIL, "reason": "Quotas."}),
        )
        .await
        .unwrap();
    assert_eq!(code(&refused), "store_closed");
    drop(tools);
    daemon.stop().await;
}

#[tokio::test]
async fn the_tools_appear_once_the_store_makes_the_member_a_developer() {
    let server = FakeAccountServer::start().await;
    server.set_store_open(true);
    let (daemon, client, mut tools) = member(&server).await;
    store_is_open(&client, true).await;
    assert_eq!(tools.tool_names().await.unwrap(), MEMBER_TOOLS);
    let refused = tools.call("developer_me", json!({})).await.unwrap();
    assert_eq!(refused["isError"], true);
    assert_eq!(code(&refused), "not_developer");

    server.make_developer(EMAIL, "Sky Studio");
    // What Settings › Developer asks each time it is shown.
    let state = client
        .call::<method::DeveloperApplicationGet>(())
        .await
        .unwrap();
    assert!(state.developer.is_some());
    assert!(tools.notified(LISTED_AGAIN, Duration::from_secs(10)).await);
    developer_tools_listed(&mut tools).await;
    let me = tools.call("developer_me", json!({})).await.unwrap();
    assert_eq!(me["isError"], false, "{me}");
    let off = tools.call("dev_plugin_logs", json!({})).await.unwrap();
    assert_eq!(code(&off), "developer_mode_off");
    drop(tools);
    daemon.stop().await;
}

#[tokio::test]
async fn a_member_applies_in_the_conversation() {
    let server = FakeAccountServer::start().await;
    server.set_store_open(true);
    let (daemon, client, mut tools) = member(&server).await;
    store_is_open(&client, true).await;
    assert_eq!(tools.tool_names().await.unwrap(), MEMBER_TOOLS);

    let application = json!({"displayName": "Sky Studio", "contact": EMAIL,
                             "reason": "Plugins that watch my quotas."});
    let applied = tools
        .call("developer_apply", application.clone())
        .await
        .unwrap();
    assert_eq!(applied["isError"], false, "{applied}");
    assert_eq!(
        applied["structuredContent"]["application"]["state"],
        "pending"
    );
    let again = tools.call("developer_apply", application).await.unwrap();
    assert_eq!(code(&again), "application_pending");
    // Settings › Developer shows the same application.
    let shown = client
        .call::<method::DeveloperApplicationGet>(())
        .await
        .unwrap();
    assert_eq!(
        shown.application.map(|application| application.state),
        Some(DeveloperApplicationStatus::Pending)
    );
    let pending = tools
        .call("developer_application", json!({}))
        .await
        .unwrap();
    assert_eq!(
        pending["structuredContent"]["application"]["state"],
        "pending"
    );

    server.make_developer(EMAIL, "Sky Studio");
    let approved = tools
        .call("developer_application", json!({}))
        .await
        .unwrap();
    assert_eq!(
        approved["structuredContent"]["application"]["state"],
        "approved"
    );
    assert!(tools.notified(LISTED_AGAIN, Duration::from_secs(10)).await);
    developer_tools_listed(&mut tools).await;

    client.call::<method::AuthLogout>(()).await.unwrap();
    assert!(tools.notified(LISTED_AGAIN, Duration::from_secs(10)).await);
    assert_eq!(tools.tool_names().await.unwrap(), Vec::<String>::new());
    drop(tools);
    daemon.stop().await;
}
