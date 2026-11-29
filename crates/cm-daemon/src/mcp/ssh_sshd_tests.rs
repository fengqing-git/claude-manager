//! The `ssh` tools against a real, throwaway sshd on this computer: commands, their output,
//! exit codes and folders, time limits and background jobs ending with their whole process
//! group, transfers through a shared folder, and a forwarded port.
//!
//! Start the sshd first (it runs as the current user on 127.0.0.1, its files under
//! /private/tmp/cm-ssh-bench; nothing touches the user's own SSH setup), then run the ignored
//! tests, then stop it:
//!
//! ```sh
//! scripts/ssh-bench/sshd.sh start
//! TMPDIR=/private/tmp/cmssh/ cargo test -p cm-daemon --features fake --lib ssh_sshd -- --ignored
//! scripts/ssh-bench/sshd.sh stop
//! ```
#![cfg(unix)]

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_platform::MemoryStore;
use cm_proto::{NewSshServer, SshAuthInput, SshRoute, TestSshServer};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_util::sync::CancellationToken;

use super::pipe::testing::{self, Program};
use super::tests::{FakeLinux, NONCE, fixture, line, say};
use super::*;
use crate::events::EventBus;
use crate::ssh_servers::SshServers;

const ROOT: &str = "/private/tmp/cm-ssh-bench";

async fn send(attach: &Program, id: u64, tool: &str, arguments: Value) {
    let request = json!({"jsonrpc": "2.0", "id": id, "method": "tools/call",
        "params": {"name": tool, "arguments": arguments}});
    attach
        .writes
        .send(Bytes::from(format!("{request}\n")))
        .await
        .unwrap();
}

async fn answer(attach: &mut Program, id: u64) -> (bool, Value) {
    let Some(ToGuest::Data(bytes)) = attach.reads.recv().await else {
        panic!("expected an answer");
    };
    let answer: Value = serde_json::from_slice(&bytes).unwrap();
    assert_eq!(answer["id"], id, "{answer}");
    let text = answer["result"]["content"][0]["text"].as_str().unwrap();
    (
        answer["result"]["isError"].as_bool().unwrap(),
        serde_json::from_str(text).unwrap(),
    )
}

async fn call(attach: &mut Program, id: u64, tool: &str, arguments: Value) -> Value {
    send(attach, id, tool, arguments).await;
    let (is_error, body) = answer(attach, id).await;
    assert!(!is_error, "{tool}: {body}");
    body
}

/// Whether a process whose command line contains `marker` still runs on the server.
async fn still_runs(attach: &mut Program, id: u64, marker: &str) -> bool {
    let found = call(
        attach,
        id,
        "run",
        json!({"server": "local", "command": format!("pgrep -f '{marker}' >/dev/null && echo yes || echo no")}),
    )
    .await;
    found["stdout"] == "yes\n"
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/ssh-bench/sshd.sh start"]
async fn the_tools_work_against_a_real_sshd() {
    let fixture = fixture().await;
    let port: u16 = std::fs::read_to_string(format!("{ROOT}/etc/port"))
        .expect("scripts/ssh-bench/sshd.sh start")
        .trim()
        .parse()
        .unwrap();
    let host_key = std::fs::read_to_string(format!("{ROOT}/etc/host_ed25519.pub")).unwrap();
    let user = nix::unistd::User::from_uid(nix::unistd::Uid::current())
        .unwrap()
        .unwrap()
        .name;
    let servers = SshServers::new(
        fixture.store.clone(),
        Arc::new(MemoryStore::new()),
        EventBus::new(),
        fixture.home.join("instances"),
        fixture.home.clone(),
    );
    fixture.host.bind_ssh(Arc::clone(&servers));
    let server = servers
        .add(NewSshServer {
            name: "local".into(),
            host: "127.0.0.1".into(),
            port,
            user: user.clone(),
            auth: SshAuthInput::KeyFile {
                path: format!("{ROOT}/etc/client_ed25519"),
                passphrase: None,
            },
            route: SshRoute::Direct,
            host_key: Some(host_key),
            note: String::new(),
            accounts: vec![fixture.sharing],
        })
        .await
        .unwrap();
    let tested = servers
        .test(TestSshServer {
            server: Some(server.id),
            draft: None,
            accept_host_key: None,
        })
        .await
        .unwrap();
    assert!(tested.is_ok, "{tested:?}");
    assert!(tested.system.is_some());

    let bridge = AccountBridge::new(fixture.sharing);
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
    let cwd = fixture.repo.to_str().unwrap().to_owned();
    say(
        &hub,
        json!({"open": 1, "nonce": NONCE, "server": crate::ssh_servers::SERVER_ID, "cwd": cwd}),
    )
    .await;
    let mut attach = loop {
        tokio::select! {
            opened = started.recv() => break opened.unwrap().1,
            message = line(&mut hub) => {
                assert!(message.get("reject").is_none(), "{message}");
                say(&hub, json!({"listening": {}})).await;
            }
        }
    };

    let ran = call(
        &mut attach,
        1,
        "run",
        json!({"server": "local", "command": "printf out; printf err >&2; exit 3"}),
    )
    .await;
    assert_eq!(
        (&ran["stdout"], &ran["stderr"], &ran["exit_code"]),
        (&json!("out"), &json!("err"), &json!(3))
    );
    let folder = format!("{ROOT}/data/it's a folder");
    call(
        &mut attach,
        2,
        "run",
        json!({"server": "local", "command": format!("mkdir -p \"{folder}\"")}),
    )
    .await;
    let ran = call(
        &mut attach,
        3,
        "run",
        json!({"server": "local", "command": "pwd\ncat", "cwd": folder, "stdin": "typed"}),
    )
    .await;
    assert_eq!(ran["stdout"], format!("{folder}\ntyped"));
    let missing = call(
        &mut attach,
        4,
        "run",
        json!({"server": "local", "command": "echo ran", "cwd": "/nonexistent/folder"}),
    )
    .await;
    assert_eq!(missing["exit_code"], 1);
    assert_eq!(missing["stdout"], "");

    // Out of time: the command and what it started end together.
    let timed_out = call(
        &mut attach,
        5,
        "run",
        json!({"server": "local", "command": "sleep 31.4321 & sleep 32.4321", "timeout_ms": 1000}),
    )
    .await;
    assert_eq!(timed_out["timed_out"], true);
    tokio::time::sleep(Duration::from_secs(4)).await;
    assert!(!still_runs(&mut attach, 6, "31.4321").await);

    // A background job, its output, and a signal to its whole group.
    let job = call(
        &mut attach,
        7,
        "job_start",
        json!({"server": "local", "command": "sleep 33.4321 & while true; do echo tick; sleep 0.2; done"}),
    )
    .await;
    let id = job["job"].as_str().unwrap().to_owned();
    let read = call(
        &mut attach,
        8,
        "job_read",
        json!({"job": id, "wait_ms": 5000}),
    )
    .await;
    assert!(
        read["output"].as_str().unwrap().starts_with("tick"),
        "{read}"
    );
    assert!(still_runs(&mut attach, 9, "33.4321").await);
    let signalled = call(
        &mut attach,
        10,
        "job_signal",
        json!({"job": id, "signal": "TERM"}),
    )
    .await;
    assert_eq!(signalled["state"], "exited", "{signalled}");
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!still_runs(&mut attach, 11, "33.4321").await);

    // A forwarded port reaches a service the server can reach.
    let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let echo_port = echo.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = echo.accept().await {
            tokio::spawn(async move {
                let (mut reader, mut writer) = stream.split();
                let _ = tokio::io::copy(&mut reader, &mut writer).await;
            });
        }
    });
    send(
        &attach,
        12,
        "forward_open",
        json!({"server": "local", "remote_port": echo_port}),
    )
    .await;
    // The hub listens for the account's MCP servers and its forwards together.
    let wanted = listen_until(&mut hub, |wanted| {
        wanted.contains(&"ssh-forward:1".to_owned())
    })
    .await;
    assert_eq!(wanted, ["user:web", "ssh-forward:1"]);
    let (is_error, opened) = answer(&mut attach, 12).await;
    assert!(!is_error, "{opened}");
    assert_eq!(opened["port"], 40001);
    say(
        &hub,
        json!({"open": 2, "nonce": NONCE, "server": "ssh-forward:1", "cwd": null}),
    )
    .await;
    let (argv, mut forwarded) = started.recv().await.unwrap();
    assert_eq!(argv[1], "attach");
    forwarded
        .writes
        .send(Bytes::from_static(b"through the server"))
        .await
        .unwrap();
    let Some(ToGuest::Data(echoed)) = forwarded.reads.recv().await else {
        panic!("expected the echo");
    };
    assert_eq!(&echoed[..], b"through the server");
    let listed = call(&mut attach, 13, "forward_list", json!({})).await;
    assert_eq!(listed["forwards"][0]["connections"], 1);
    call(
        &mut attach,
        14,
        "forward_close",
        json!({"forward": "ssh-forward:1"}),
    )
    .await;
    listen_until(&mut hub, |wanted| {
        !wanted.contains(&"ssh-forward:1".to_owned())
    })
    .await;

    // Transfers between a shared folder (on this computer) and the server.
    std::fs::write(fixture.repo.join("upload.txt"), "shared file").unwrap();
    let uploaded = call(
        &mut attach,
        15,
        "upload",
        json!({"server": "local", "source": "upload.txt", "destination": format!("{ROOT}/data/uploaded.txt")}),
    )
    .await;
    assert_eq!(uploaded["state"], "done", "{uploaded}");
    let downloaded = call(
        &mut attach,
        16,
        "download",
        json!({"server": "local", "source": format!("{ROOT}/data/uploaded.txt"), "destination": "back.txt"}),
    )
    .await;
    assert_eq!(downloaded["state"], "done", "{downloaded}");
    assert_eq!(
        std::fs::read_to_string(fixture.repo.join("back.txt")).unwrap(),
        "shared file"
    );

    // Paths only Linux has go through Linux itself (here, this computer's /bin/sh).
    let private = format!("{ROOT}/data/linux-private");
    std::fs::create_dir_all(&private).unwrap();
    std::fs::write(format!("{private}/notes.txt"), "private file").unwrap();
    let uploaded = call(
        &mut attach,
        18,
        "upload",
        json!({"server": "local", "source": format!("{private}/notes.txt"), "destination": format!("{ROOT}/data/from-linux.txt")}),
    )
    .await;
    assert_eq!(uploaded["state"], "done", "{uploaded}");
    let downloaded = call(
        &mut attach,
        19,
        "download",
        json!({"server": "local", "source": format!("{ROOT}/data/from-linux.txt"), "destination": format!("{private}/back.txt")}),
    )
    .await;
    assert_eq!(downloaded["state"], "done", "{downloaded}");
    assert_eq!(
        std::fs::read_to_string(format!("{private}/back.txt")).unwrap(),
        "private file"
    );

    // Ending the MCP connection ends its jobs with their groups.
    call(
        &mut attach,
        17,
        "job_start",
        json!({"server": "local", "command": "sleep 34.4321"}),
    )
    .await;
    drop(attach);
    tokio::time::sleep(Duration::from_secs(5)).await;
    let connection_check = cm_ssh::Connection::open(
        &bench_route(port, &user),
        &cm_ssh::ConnectOptions::default(),
    )
    .await
    .unwrap()
    .0;
    let output = connection_check
        .exec(cm_ssh::ExecRequest {
            command: "pgrep -f 34.4321 || echo none".into(),
            stdin: None,
            timeout: Duration::from_secs(5),
            max_output: 1024,
        })
        .await
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&output.stdout), "none\n");
    connections.cancel();
    serving.abort();
}

/// Answers the hub's listen requests (port 40001 for forwards) until one `matches`.
async fn listen_until(hub: &mut Program, matches: impl Fn(&[String]) -> bool) -> Vec<String> {
    loop {
        let message = line(hub).await;
        let Some(listen) = message["listen"].as_array() else {
            continue;
        };
        let wanted: Vec<String> = listen
            .iter()
            .map(|item| item["server"].as_str().unwrap().to_owned())
            .collect();
        let ports: serde_json::Map<String, Value> = wanted
            .iter()
            .map(|server| {
                let port = if server.starts_with("ssh-forward:") {
                    40001
                } else {
                    52456
                };
                (server.clone(), json!(port))
            })
            .collect();
        say(hub, json!({"listening": ports})).await;
        if matches(&wanted) {
            return wanted;
        }
    }
}

/// A route straight to the bench sshd with its client key, outside Claude Manager.
fn bench_route(port: u16, user: &str) -> cm_ssh::Route {
    let key = std::fs::read_to_string(format!("{ROOT}/etc/client_ed25519")).unwrap();
    let host_key = std::fs::read_to_string(format!("{ROOT}/etc/host_ed25519.pub")).unwrap();
    cm_ssh::Route {
        transport: cm_ssh::Transport::Direct,
        hops: vec![cm_ssh::Hop {
            host: "127.0.0.1".into(),
            port,
            user: user.to_owned(),
            credentials: cm_ssh::Credentials::Key(Arc::new(
                cm_ssh::decode_private_key(&key, None).unwrap(),
            )),
            host_key: cm_ssh::HostKeyCheck::Expect(
                cm_ssh::HostKey::parse_openssh(&host_key).unwrap(),
            ),
        }],
    }
}
