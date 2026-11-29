//! `ssh.connect`: the bytes of an SSH connection into an account's Linux. The accounts run on
//! cm-instance's fake hypervisor, whose in-process guest forwards port 22 to a listener of the
//! test's own, so no SSH server and no real `ssh` take part. A real sign-in needs a real VM
//! and the `cm ssh-proxy` command, and has no automated test yet.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::Client;
use cm_model::InstanceId;
use cm_proto::{
    ErrorCode, ExitStatus, InstanceState, PreferencesPatch, StartInstance, StopInstance,
    StreamCommand, StreamEvent, TtySize, method,
};
use common::real::{RealDaemon, until};
use common::ssh::{ALIAS, Ending, SshStream, access, disable, enable, target};
use common::{WAIT, eventually};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// A daemon with one account, `Work`, whose Linux forwards port 22 to `sshd`.
struct Fixture {
    daemon: RealDaemon,
    client: Client,
    id: InstanceId,
    /// Stands in for the SSH server inside Linux.
    sshd: TcpListener,
}

impl Fixture {
    /// The account is running and has SSH access.
    async fn ready() -> Self {
        let fixture = Self::new().await;
        fixture.start().await;
        enable(&fixture.client, "Work").await.unwrap();
        fixture
    }

    /// The account exists and has never run.
    async fn new() -> Self {
        let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
        let id = ids[0];
        let sshd = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        daemon
            .hypervisor
            .os
            .lock()
            .unwrap()
            .tcp_services
            .insert(22, sshd.local_addr().unwrap());
        Self {
            daemon,
            client,
            id,
            sshd,
        }
    }

    async fn start(&self) {
        self.client
            .call::<method::InstanceStart>(StartInstance {
                instance: "Work".into(),
                wait: true,
            })
            .await
            .unwrap();
    }

    async fn stop(&self) {
        self.client
            .call::<method::InstanceStop>(StopInstance {
                instance: "Work".into(),
                force: false,
            })
            .await
            .unwrap();
    }

    async fn state(&self) -> InstanceState {
        self.client
            .call::<method::InstanceGet>(target("Work"))
            .await
            .unwrap()
            .status
            .state
    }

    async fn open(&self) -> SshStream {
        SshStream::open(&self.daemon.daemon, "Work").await.unwrap()
    }

    /// The connection Linux's SSH server got.
    async fn accepted(&self) -> TcpStream {
        tokio::time::timeout(WAIT, self.sshd.accept())
            .await
            .expect("the connection reaches Linux")
            .unwrap()
            .0
    }
}

#[tokio::test]
async fn connecting_needs_ssh_access_and_a_running_account_and_starts_nothing() {
    let fixture = Fixture::new().await;
    let refuse = |instance: &'static str| async {
        SshStream::open(&fixture.daemon.daemon, instance)
            .await
            .err()
            .expect("the connection is refused")
    };
    assert_eq!(refuse("nobody").await.code, ErrorCode::NotFound);
    assert_eq!(refuse("Work").await.code, ErrorCode::SshAccessDisabled);
    fixture.start().await;
    assert_eq!(refuse("Work").await.code, ErrorCode::SshAccessDisabled);

    enable(&fixture.client, "Work").await.unwrap();
    fixture.stop().await;
    for reference in ["Work", "claude1", "1"] {
        let stopped = refuse(reference).await;
        assert_eq!(stopped.code, ErrorCode::InstanceNotRunning);
        assert_eq!(stopped.param("account"), Some("claude1"));
    }
    let by_id = SshStream::open(&fixture.daemon.daemon, &fixture.id.to_string()).await;
    assert_eq!(by_id.err().unwrap().code, ErrorCode::InstanceNotRunning);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(fixture.state().await, InstanceState::Stopped);
    assert_eq!(
        access(&fixture.client, ALIAS).await.state,
        cm_proto::SshAccessState::Stopped
    );
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn bytes_travel_both_ways_and_the_end_of_input_reaches_linux() {
    let fixture = Fixture::ready().await;
    let mut stream = fixture.open().await;
    let mut linux = fixture.accepted().await;

    stream.send(b"SSH-2.0-client\r\n").await;
    let mut greeting = [0u8; 16];
    linux.read_exact(&mut greeting).await.unwrap();
    assert_eq!(&greeting, b"SSH-2.0-client\r\n");
    linux.write_all(b"SSH-2.0-server\r\n").await.unwrap();
    assert_eq!(stream.read(16).await, b"SSH-2.0-server\r\n");

    // More than fits in any one buffer on the way, in both directions at once.
    let outgoing: Vec<u8> = (0..600_000u32).map(|index| (index % 251) as u8).collect();
    let incoming: Vec<u8> = (0..500_000u32).map(|index| (index % 241) as u8).collect();
    let expected = outgoing.clone();
    let reply = incoming.clone();
    let server = tokio::spawn(async move {
        let (mut read, mut write) = linux.split();
        let writing = async {
            write.write_all(&reply).await.unwrap();
        };
        let reading = async {
            let mut received = Vec::new();
            // The end of the client's input arrives while this side can still answer.
            read.read_to_end(&mut received).await.unwrap();
            received
        };
        let ((), received) = tokio::join!(writing, reading);
        assert_eq!(received.len(), expected.len());
        assert!(received == expected);
        write
            .write_all(b"answer after the end of input")
            .await
            .unwrap();
        write.shutdown().await.unwrap();
    });
    // Commands for terminals mean nothing here and are ignored.
    stream
        .command(&StreamCommand::Resize(TtySize { cols: 80, rows: 24 }))
        .await;
    for chunk in outgoing.chunks(64 * 1024) {
        stream.send(chunk).await;
    }
    stream.end_input().await;
    let (received, ending) = stream.finish().await;
    let (bulk, tail) = received.split_at(incoming.len());
    assert!(bulk == incoming.as_slice());
    assert_eq!(tail, b"answer after the end of input");
    assert_eq!(ending, Ending::Said(StreamEvent::Exit(ExitStatus::Code(0))));
    server.await.unwrap();
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn a_client_that_leaves_closes_the_connection_in_linux() {
    let fixture = Fixture::ready().await;
    for leave_politely in [true, false] {
        let mut stream = fixture.open().await;
        let mut linux = fixture.accepted().await;
        stream.send(b"hello").await;
        let mut hello = [0u8; 5];
        linux.read_exact(&mut hello).await.unwrap();
        if leave_politely {
            stream.command(&StreamCommand::Close {}).await;
        }
        drop(stream);
        let mut rest = Vec::new();
        let ended = tokio::time::timeout(WAIT, linux.read_to_end(&mut rest))
            .await
            .expect("Linux sees the connection end");
        assert!(ended.is_err() || rest.is_empty());
    }
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn stopping_the_account_ends_its_connections() {
    let fixture = Fixture::ready().await;
    let mut stream = fixture.open().await;
    let mut linux = fixture.accepted().await;
    stream.send(b"before").await;
    let mut before = [0u8; 6];
    linux.read_exact(&mut before).await.unwrap();

    fixture.stop().await;
    let ended = stream.failure().await;
    assert_eq!(ended.code, ErrorCode::InstanceNotRunning);
    assert_eq!(ended.param("account"), Some("claude1"));
    let refused = SshStream::open(&fixture.daemon.daemon, "Work").await;
    assert_eq!(refused.err().unwrap().code, ErrorCode::InstanceNotRunning);
    assert_eq!(fixture.state().await, InstanceState::Stopped);
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn turning_access_off_ends_connections_and_refuses_new_ones() {
    let fixture = Fixture::ready().await;
    let mut first = fixture.open().await;
    let mut second = fixture.open().await;
    let _linux = (fixture.accepted().await, fixture.accepted().await);

    disable(&fixture.client, "Work").await.unwrap();
    for stream in [&mut first, &mut second] {
        assert_eq!(stream.failure().await.code, ErrorCode::SshAccessDisabled);
    }
    let refused = SshStream::open(&fixture.daemon.daemon, "Work").await;
    assert_eq!(refused.err().unwrap().code, ErrorCode::SshAccessDisabled);
    assert_eq!(fixture.state().await, InstanceState::Running);

    // On again, connections work again.
    enable(&fixture.client, "Work").await.unwrap();
    let mut again = fixture.open().await;
    let mut linux = fixture.accepted().await;
    again.send(b"back").await;
    let mut back = [0u8; 4];
    linux.read_exact(&mut back).await.unwrap();
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn a_connection_does_not_keep_an_idle_account_running() {
    let fixture = Fixture::ready().await;
    let mut stream = fixture.open().await;
    let mut linux = fixture.accepted().await;
    stream.send(b"idle").await;
    let mut idle = [0u8; 4];
    linux.read_exact(&mut idle).await.unwrap();

    // One "minute" lasts 100 ms in these daemons.
    fixture
        .client
        .call::<method::PrefsUpdate>(PreferencesPatch {
            idle_stop_minutes: Some(1),
            ..PreferencesPatch::default()
        })
        .await
        .unwrap();
    eventually(|| async { fixture.state().await == InstanceState::Stopped }).await;
    let (rest, _ending) = stream.finish().await;
    assert!(rest.is_empty());
    let refused = SshStream::open(&fixture.daemon.daemon, "Work").await;
    assert_eq!(refused.err().unwrap().code, ErrorCode::InstanceNotRunning);
    assert_eq!(fixture.state().await, InstanceState::Stopped);
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn the_first_connection_after_a_start_finds_its_key_in_linux() {
    let fixture = Fixture::ready().await;
    let key = std::fs::read_to_string(
        fixture
            .daemon
            .daemon
            .home()
            .join(".ssh")
            .join(common::ssh::MANAGED_FOLDER)
            .join(format!("keys/{ALIAS}.pub")),
    )
    .unwrap();
    let key = key.split(' ').nth(1).unwrap().to_owned();
    let keys = || {
        fixture
            .daemon
            .hypervisor
            .os
            .lock()
            .unwrap()
            .local_ssh_keys
            .clone()
    };
    fixture.stop().await;
    // As if this Linux were a copy that never heard of the key.
    fixture.daemon.hypervisor.os.lock().unwrap().local_ssh_keys = None;

    fixture.start().await;
    let _stream = fixture.open().await;
    assert_eq!(keys(), Some(vec![key]));
    until(|| keys().is_some()).await;
    fixture.daemon.stop().await;
}

#[tokio::test]
async fn an_account_takes_only_so_many_connections_at_once() {
    let fixture = Fixture::ready().await;
    let mut open = Vec::new();
    for _ in 0..16 {
        open.push(fixture.open().await);
    }
    let refused = SshStream::open(&fixture.daemon.daemon, "Work").await;
    assert_eq!(refused.err().unwrap().code, ErrorCode::Busy);
    open.pop();
    // The place comes back once the daemon has seen the client leave.
    eventually(|| async {
        SshStream::open(&fixture.daemon.daemon, "Work")
            .await
            .is_ok()
    })
    .await;
    fixture.daemon.stop().await;
}
