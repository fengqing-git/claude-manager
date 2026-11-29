//! SSH access with every log line of this workspace's crates captured: the private key and
//! what travels over a connection never appear, and a connection leaves its byte counts. A
//! file of its own, because the log subscriber is process-wide.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use cm_proto::{StartInstance, method};
use common::WAIT;
use common::real::RealDaemon;
use common::ssh::{ALIAS, MANAGED_FOLDER, SshStream, disable, enable, target};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test]
async fn keys_and_traffic_never_reach_the_log() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter(
            "cm_daemon=trace,cm_instance=trace,cm_guest=trace,cm_platform=trace,cm_vm=trace",
        )
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let sshd = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    daemon
        .hypervisor
        .os
        .lock()
        .unwrap()
        .tcp_services
        .insert(22, sshd.local_addr().unwrap());
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    enable(&client, "Work").await.unwrap();
    let keys = daemon
        .daemon
        .home()
        .join(".ssh")
        .join(MANAGED_FOLDER)
        .join("keys");
    let private = std::fs::read_to_string(keys.join(ALIAS)).unwrap();

    let mut stream = SshStream::open(&daemon.daemon, "Work").await.unwrap();
    let (mut linux, _) = tokio::time::timeout(WAIT, sshd.accept())
        .await
        .unwrap()
        .unwrap();
    stream.send(b"TYPED-INTO-THE-CONNECTION").await;
    let mut typed = [0u8; 25];
    linux.read_exact(&mut typed).await.unwrap();
    linux.write_all(b"PRINTED-BY-LINUX").await.unwrap();
    assert_eq!(stream.read(16).await, b"PRINTED-BY-LINUX");
    let program = common::ssh::program(daemon.daemon.dir.path());
    std::fs::write(
        format!("{}.fails", program.display()),
        "SAID-BY-SSH: Permission denied (publickey).\n",
    )
    .unwrap();
    let tested = client
        .call::<method::SshTest>(target("Work"))
        .await
        .unwrap();
    assert!(!tested.is_reachable);
    disable(&client, "Work").await.unwrap();
    stream.failure().await;
    daemon.stop().await;

    let logs = String::from_utf8_lossy(&captured.0.lock().unwrap()).into_owned();
    let id = ids[0].to_string();
    for expected in [
        "turned SSH access on",
        "an SSH connection closed",
        "sent=25",
        "received=16",
        "turned SSH access off",
        id.as_str(),
    ] {
        assert!(logs.contains(expected), "{expected:?} is missing:\n{logs}");
    }
    let key_lines = private.lines().filter(|line| !line.starts_with("-----"));
    for secret in key_lines.chain([
        "TYPED-INTO-THE-CONNECTION",
        "PRINTED-BY-LINUX",
        "SAID-BY-SSH",
        "PRIVATE KEY",
    ]) {
        assert!(!logs.contains(secret), "the log shows {secret}:\n{logs}");
    }
}
