//! `sshServer.test` and `sshServer.terminal` against a real, throwaway sshd on this computer.
//!
//! Start the sshd first (it runs as the current user on 127.0.0.1, its files under
//! /private/tmp/cm-ssh-bench; nothing touches the user's own SSH setup), then run the ignored
//! tests, then stop it:
//!
//! ```sh
//! scripts/ssh-bench/sshd.sh start
//! TMPDIR=/private/tmp/cmssh/ cargo test -p cm-daemon --features fake --test ssh_servers_sshd -- --ignored
//! scripts/ssh-bench/sshd.sh stop
//! ```
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use bytes::Bytes;
use cm_client::SessionEvent;
use cm_proto::method;
use cm_proto::{
    ErrorCode, ExitStatus, NewSshServer, OpenSshTerminal, SshAuthInput, SshHostKeyStatus, SshRoute,
    SshServerTarget, TestSshServer, TtySize,
};
use common::TestDaemon;

const ROOT: &str = "/private/tmp/cm-ssh-bench";

fn bench_server(name: &str, host_key: Option<String>) -> NewSshServer {
    NewSshServer {
        name: name.into(),
        host: "127.0.0.1".into(),
        port: std::fs::read_to_string(format!("{ROOT}/etc/port"))
            .expect("scripts/ssh-bench/sshd.sh start")
            .trim()
            .parse()
            .unwrap(),
        user: nix::unistd::User::from_uid(nix::unistd::Uid::current())
            .unwrap()
            .unwrap()
            .name,
        auth: SshAuthInput::KeyFile {
            path: format!("{ROOT}/etc/client_ed25519"),
            passphrase: None,
        },
        route: SshRoute::Direct,
        host_key,
        note: String::new(),
        accounts: Vec::new(),
    }
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/ssh-bench/sshd.sh start"]
async fn a_new_key_is_shown_then_trusted_and_a_terminal_runs_a_shell() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let server = client
        .call::<method::SshServerAdd>(bench_server("bench", None))
        .await
        .unwrap();
    let test = |accept: Option<String>| TestSshServer {
        server: Some(server.id),
        draft: None,
        accept_host_key: accept,
    };
    // Nothing trusted yet: the test stops before signing in and shows the key.
    let first = client
        .call::<method::SshServerTest>(test(None))
        .await
        .unwrap();
    assert!(!first.is_ok);
    let shown = first.host_key.unwrap();
    assert_eq!(shown.status, SshHostKeyStatus::New);
    assert_eq!(first.error.unwrap().code, ErrorCode::SshHostKeyUnknown);
    let expected = std::fs::read_to_string(format!("{ROOT}/etc/host_ed25519.pub")).unwrap();
    assert!(expected.starts_with(&shown.key));
    let refused = cm_client::attach_ssh_terminal(
        &daemon.options(),
        OpenSshTerminal {
            server: server.id,
            tty: TtySize { cols: 80, rows: 24 },
        },
    )
    .await;
    let Err(refused) = refused else {
        panic!("an untrusted server opens no terminal");
    };
    assert_eq!(refused.code, ErrorCode::SshHostKeyUnknown);

    // Accepted: it signs in, and the saved server keeps the key.
    let second = client
        .call::<method::SshServerTest>(test(Some(shown.key.clone())))
        .await
        .unwrap();
    assert!(second.is_ok, "{second:?}");
    assert_eq!(second.host_key.unwrap().status, SshHostKeyStatus::Trusted);
    assert!(second.latency_ms.is_some());
    assert!(second.server_version.unwrap().starts_with("SSH-2.0-"));
    let listed = client.call::<method::SshServerList>(()).await.unwrap();
    assert!(listed[0].host_key.is_some());

    let mut terminal = cm_client::attach_ssh_terminal(
        &daemon.options(),
        OpenSshTerminal {
            server: server.id,
            tty: TtySize { cols: 80, rows: 24 },
        },
    )
    .await
    .unwrap();
    assert_eq!(terminal.next_event().await, Some(SessionEvent::Ready));
    let control = terminal.control();
    control.resize(100, 30).await.unwrap();
    control
        .send_input(Bytes::from_static(b"echo marker-$((40+2)); stty size\n"))
        .await
        .unwrap();
    let mut seen = String::new();
    tokio::time::timeout(Duration::from_secs(20), async {
        while !(seen.contains("marker-42") && seen.contains("30 100")) {
            match terminal.next_event().await {
                Some(SessionEvent::Stdout(bytes)) => {
                    seen.push_str(&String::from_utf8_lossy(&bytes))
                }
                other => panic!("unexpected {other:?} after {seen:?}"),
            }
        }
    })
    .await
    .unwrap();
    let activity = client
        .call::<method::SshServerActivityList>(())
        .await
        .unwrap();
    assert_eq!(activity[0].terminals, 1);
    assert!(activity[0].connections >= 1);
    control
        .send_input(Bytes::from_static(b"exit 4\n"))
        .await
        .unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(20), terminal.wait())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(ended, ExitStatus::Code(4));

    // Removing the server ends its terminals.
    let mut terminal = cm_client::attach_ssh_terminal(
        &daemon.options(),
        OpenSshTerminal {
            server: server.id,
            tty: TtySize { cols: 80, rows: 24 },
        },
    )
    .await
    .unwrap();
    assert_eq!(terminal.next_event().await, Some(SessionEvent::Ready));
    client
        .call::<method::SshServerRemove>(SshServerTarget { server: server.id })
        .await
        .unwrap();
    let ended = tokio::time::timeout(Duration::from_secs(20), terminal.wait())
        .await
        .unwrap();
    assert!(ended.is_err(), "{ended:?}");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs scripts/ssh-bench/sshd.sh start"]
async fn an_accepted_key_is_kept_even_when_signing_in_fails_and_new_keys_never_sign_in() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let host_key = std::fs::read_to_string(format!("{ROOT}/etc/host_ed25519.pub")).unwrap();
    // A key the server does not list.
    let mut new = bench_server("not-installed", None);
    new.auth = SshAuthInput::Generate {
        install_password: None,
    };
    let server = client.call::<method::SshServerAdd>(new).await.unwrap();
    let tested = client
        .call::<method::SshServerTest>(TestSshServer {
            server: Some(server.id),
            draft: None,
            accept_host_key: Some(host_key.clone()),
        })
        .await
        .unwrap();
    assert!(!tested.is_ok);
    assert_eq!(tested.error.unwrap().code, ErrorCode::SshAuthFailed);
    assert_eq!(tested.host_key.unwrap().status, SshHostKeyStatus::Trusted);
    let listed = client.call::<method::SshServerList>(()).await.unwrap();
    assert!(listed[0].host_key.is_some(), "the confirmed key is kept");

    let template = bench_server("draft", None);
    let draft = client
        .call::<method::SshServerTest>(TestSshServer {
            server: None,
            draft: Some(Box::new(cm_proto::DraftSshServer {
                base: None,
                host: template.host,
                port: template.port,
                user: template.user.clone(),
                auth: SshAuthInput::Generate {
                    install_password: None,
                },
                route: SshRoute::Direct,
            })),
            accept_host_key: Some(host_key),
        })
        .await
        .unwrap();
    assert!(!draft.is_ok);
    let error = draft.error.unwrap();
    assert_eq!(error.code, ErrorCode::SshAuthFailed);
    assert_eq!(error.param("user"), Some(template.user.as_str()));
    assert_eq!(draft.host_key.unwrap().status, SshHostKeyStatus::Trusted);
    daemon.stop().await;
}
