//! Shared folders and SSH servers as plugins reach them: what only the person decides is
//! refused before the daemon sees it (`plugins::checks::{folders, ssh}`). Which folders a plugin
//! may share and what the accounts it adds may do, the daemon checks itself
//! (`handlers::folders::share_tests`).

use cm_model::{FolderId, ProxyId, SshServerId};
use cm_plugin_channel::ErrorCode;
use cm_plugin_channel::exports::AttachKind;
use serde_json::{Value, json};

use super::fakes::{Run, account, alice, bob, grant};
use super::params::{answered, asked, call, refusal, refused};

/// `path` as this computer spells it.
fn native(path: &str) -> String {
    if cfg!(windows) {
        format!("C:{}", path.replace('/', "\\"))
    } else {
        path.to_owned()
    }
}

fn folder_json(path: &str) -> Value {
    json!({
        "id": FolderId::generate().to_string(),
        "path": native(path),
        "instances": [alice().to_string()],
        "readOnly": [],
        "state": "ok",
        "createdAt": "2026-12-01T00:00:00Z",
    })
}

#[tokio::test(start_paused = true)]
async fn plugins_share_folders_but_never_replace_shared_ones() {
    let run = Run::start(grant(AttachKind::App, &["folders"], &[])).await;
    answered(&run, "folders.add", folder_json("/Users/alice/code"));
    let add = |replace: bool| json!({ "path": native("/Users/alice/code"), "instances": ["alice"], "replace": replace });
    call(&run, "folders.add", add(false)).await.unwrap();
    assert_eq!(
        refusal(call(&run, "folders.add", add(true)).await),
        refused("only_the_person", "replace")
    );
    assert_eq!(asked(&run, "folders.add"), 1);

    answered(&run, "folders.setAccess", folder_json("/Users/alice/code"));
    let access = json!({ "id": FolderId::generate().to_string(), "instances": [alice(), bob()] });
    call(&run, "folders.setAccess", access).await.unwrap();
    assert_eq!(asked(&run, "folders.setAccess"), 1, "the daemon checks it");
}

#[tokio::test(start_paused = true)]
async fn plugins_make_folders_read_only_but_never_writable() {
    let run = Run::start(grant(AttachKind::App, &["folders"], &[])).await;
    answered(
        &run,
        "folders.setReadOnly",
        folder_json("/Users/alice/code"),
    );
    let set = |read_only: bool| json!({ "id": FolderId::generate().to_string(), "instance": alice(), "readOnly": read_only });
    call(&run, "folders.setReadOnly", set(true)).await.unwrap();
    assert_eq!(
        refusal(call(&run, "folders.setReadOnly", set(false)).await),
        refused("reads_only", "readOnly")
    );
    assert_eq!(asked(&run, "folders.setReadOnly"), 1);
}

#[tokio::test(start_paused = true)]
async fn plugins_ask_only_about_paths_inside_shared_folders() {
    let run = Run::start(grant(AttachKind::App, &["folders"], &[])).await;
    answered(
        &run,
        "folders.list",
        json!([folder_json("/Users/alice/code")]),
    );
    let check = |path: &str| json!({ "path": native(path), "instance": "alice" });
    for path in [
        "/Users/alice",
        "/Users/alice/.ssh",
        "/Users/alice/codex",
        "/Users/alice/code/../.ssh",
        "/etc",
    ] {
        assert_eq!(
            refusal(call(&run, "folders.check", check(path)).await),
            refused("shared_only", "path"),
            "{path}"
        );
    }
    assert_eq!(asked(&run, "folders.check"), 0);

    let answer = |suggestion: &str| json!({ "folder": null, "isShared": false, "suggestion": native(suggestion) });
    answered(&run, "folders.check", answer("/Users/alice/secret"));
    let led_out = call(&run, "folders.check", check("/Users/alice/code/link"))
        .await
        .unwrap();
    assert_eq!(led_out["suggestion"], Value::Null, "{led_out}");
    answered(&run, "folders.check", answer("/Users/alice/code"));
    let inside = call(&run, "folders.check", check("/Users/alice/code/app"))
        .await
        .unwrap();
    assert_eq!(inside["suggestion"], json!(native("/Users/alice/code")));
    assert_eq!(asked(&run, "folders.check"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_plugin_of_accounts_asks_only_about_its_own() {
    let run = Run::start(grant(AttachKind::Account, &["folders"], &[alice()])).await;
    answered(
        &run,
        "folders.list",
        json!([folder_json("/Users/alice/code")]),
    );
    answered(
        &run,
        "folders.check",
        json!({ "folder": null, "isShared": false, "suggestion": null }),
    );
    let check =
        |instance: &str| json!({ "path": native("/Users/alice/code"), "instance": instance });
    call(&run, "folders.check", check("alice")).await.unwrap();
    let error = call(&run, "folders.check", check("bob")).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Denied);
    for api in ["folders.add", "folders.setAccess", "folders.setReadOnly"] {
        let error = call(&run, api, json!({})).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Denied, "{api}");
    }
    assert_eq!(asked(&run, "folders.check"), 1);
}

fn server(changes: Value) -> Value {
    let mut server = json!({
        "name": "build",
        "host": "8.8.8.8",
        "port": 22,
        "user": "me",
        "auth": { "kind": "password", "password": "secret" },
        "route": { "kind": "direct" },
    });
    for (key, value) in changes.as_object().unwrap() {
        server[key] = value.clone();
    }
    server
}

#[tokio::test(start_paused = true)]
async fn plugins_add_servers_on_the_internet_without_what_only_the_person_gives() {
    let run = Run::start(grant(AttachKind::App, &["ssh"], &[])).await;
    answered(&run, "sshServers.add", json!({}));
    call(&run, "sshServers.add", server(json!({})))
        .await
        .unwrap();
    let key = json!({ "kind": "keyFile", "path": native("/Users/alice/.ssh/id_ed25519") });
    let signs_in = json!({ "kind": "generate", "installPassword": "secret" });
    for (changes, field) in [
        (json!({ "note": "deploys go here" }), "note"),
        (
            json!({ "hostKey": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAA" }),
            "hostKey",
        ),
        (json!({ "accounts": [alice()] }), "accounts"),
        (json!({ "auth": key }), "auth"),
        (json!({ "auth": signs_in }), "auth"),
    ] {
        assert_eq!(
            refusal(call(&run, "sshServers.add", server(changes)).await),
            refused("only_the_person", field)
        );
    }
    for route in [
        json!({ "kind": "jump", "via": SshServerId::generate().to_string() }),
        json!({ "kind": "proxy", "proxy": ProxyId::generate().to_string() }),
    ] {
        assert_eq!(
            refusal(call(&run, "sshServers.add", server(json!({ "route": route }))).await),
            refused("direct_only", "route")
        );
    }
    for host in [
        "127.0.0.1",
        "10.0.0.2",
        "172.16.5.4",
        "192.168.1.10",
        "169.254.169.254",
        "100.64.1.1",
        "[::1]",
        "fd00::5",
        "fe80::1",
    ] {
        assert_eq!(
            refusal(call(&run, "sshServers.add", server(json!({ "host": host }))).await),
            refused("internet_only", "host"),
            "{host}"
        );
    }
    let on_the_internet = server(json!({ "host": "2001:4860:4860::8888" }));
    call(&run, "sshServers.add", on_the_internet).await.unwrap();
    let new_key = server(json!({ "auth": { "kind": "generate" } }));
    call(&run, "sshServers.add", new_key).await.unwrap();
    assert_eq!(asked(&run, "sshServers.add"), 3);
}

#[tokio::test(start_paused = true)]
async fn plugins_only_take_accounts_away_from_servers() {
    let run = Run::start(grant(AttachKind::App, &["ssh"], &[])).await;
    let id = SshServerId::generate().to_string();
    answered(
        &run,
        "sshServers.list",
        json!([{
            "id": id,
            "name": "build",
            "host": "8.8.8.8",
            "port": 22,
            "user": "me",
            "auth": { "kind": "password" },
            "route": { "kind": "direct" },
            "hostKey": null,
            "note": "",
            "accounts": [alice(), bob()],
            "createdAt": "2026-12-01T00:00:00Z",
            "updatedAt": "2026-12-01T00:00:00Z",
        }]),
    );
    answered(&run, "sshServers.setAccess", json!({}));
    let access = |accounts: Value| json!({ "server": id, "accounts": accounts });
    call(
        &run,
        "sshServers.setAccess",
        access(json!([alice(), bob()])),
    )
    .await
    .unwrap();
    call(&run, "sshServers.setAccess", access(json!([alice()])))
        .await
        .unwrap();
    assert_eq!(
        refusal(
            call(
                &run,
                "sshServers.setAccess",
                access(json!([alice(), account(3)]))
            )
            .await
        ),
        refused("revokes_only", "accounts")
    );
    let elsewhere = json!({ "server": SshServerId::generate().to_string(), "accounts": [] });
    let error = call(&run, "sshServers.setAccess", elsewhere)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
    assert_eq!(asked(&run, "sshServers.setAccess"), 2);
}

#[tokio::test(start_paused = true)]
async fn a_plugin_of_accounts_manages_no_servers() {
    let run = Run::start(grant(AttachKind::Account, &["ssh"], &[alice()])).await;
    let access = json!({ "server": SshServerId::generate().to_string(), "accounts": [] });
    for (api, params) in [
        ("sshServers.add", server(json!({}))),
        ("sshServers.setAccess", access),
    ] {
        let error = call(&run, api, params).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::Denied, "{api}");
    }
    assert_eq!(run.host.calls(), []);
}

#[tokio::test(start_paused = true)]
async fn what_only_the_person_does_with_folders_servers_and_images_stays_closed() {
    let run = Run::start(grant(
        AttachKind::App,
        &["folders", "ssh", "chat.send"],
        &[],
    ))
    .await;
    let folder = json!({ "id": FolderId::generate().to_string() });
    let image = json!({ "instance": alice(), "data": "iVBO" });
    let key = json!({ "server": SshServerId::generate().to_string(), "password": "secret" });
    for (api, params, expected) in [
        // Closed until only the same folder may be accepted again.
        ("folders.refresh", folder, ErrorCode::Unavailable),
        // Closed until the image can wait under the plugin's name.
        ("chats.addImage", image, ErrorCode::Unavailable),
        // Never open: the person's hosts and key files; signing in with a password.
        ("sshServers.scanConfig", Value::Null, ErrorCode::Unavailable),
        ("sshServers.installKey", key.clone(), ErrorCode::Unavailable),
        ("sshServer.scanConfig", Value::Null, ErrorCode::Denied),
        ("sshServer.installKey", key, ErrorCode::Denied),
    ] {
        let error = call(&run, api, params).await.unwrap_err();
        assert_eq!(error.code, expected, "{api}");
    }
    assert_eq!(run.host.calls(), []);
}
