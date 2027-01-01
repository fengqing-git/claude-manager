//! The MCP connections of an account with 64 conversations, the whole way from its hub through
//! the daemon and back into its Linux, which is cm-instance's stand-in with the real SSH limits.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::Client;
use cm_instance::testing::FakeVm;
use cm_proto::{StartInstance, StopInstance, method};
use common::real::{RealDaemon, until};
use serde_json::{Value, json};

const CONVERSATIONS: usize = 64;

/// What the hub asks for: `index` counts through the conversations, then through their servers.
/// The daemon answers this server itself, so no program starts on this computer.
fn ask(index: usize) -> Value {
    let conversation = index % CONVERSATIONS;
    json!({
        "open": index + 1,
        "nonce": "00112233445566778899aabbccddeeff",
        "server": "builtin:feedback",
        "cwd": "/",
        "caller": {
            "pid": 1000 + conversation,
            "session": format!("00000000-0000-4000-8000-{conversation:012}"),
        },
    })
}

async fn start(client: &Client) {
    let start = StartInstance {
        instance: "Work".into(),
        wait: true,
    };
    client.call::<method::InstanceStart>(start).await.unwrap();
}

/// Waits until Linux carries so many, one number for each SSH connection: first the one that the
/// terminals share.
async fn carries(vm: &FakeVm, expected: &[usize]) {
    let deadline = tokio::time::Instant::now() + common::patience();
    while vm.attached() != expected {
        assert!(
            tokio::time::Instant::now() < deadline,
            "{:?}, not {expected:?}",
            vm.attached()
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn sixty_four_conversations_that_open_together_are_all_carried() {
    let (daemon, client, _) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let asks = |count: usize| (0..count).map(ask).collect();
    // The six servers each has from Claude Manager, and two of the person's own.
    daemon.hypervisor.os.lock().unwrap().mcp_asks = asks(CONVERSATIONS * 8);
    start(&client).await;
    let vm = daemon.last_vm();
    carries(&vm, &[0, 192, 192, 128]).await;

    let stop = StopInstance {
        instance: "Work".into(),
        force: false,
    };
    client.call::<method::InstanceStop>(stop).await.unwrap();
    until(|| vm.attached().is_empty()).await;

    // Their places are free again. After so many at once new ones may come ten a second.
    tokio::time::sleep(Duration::from_secs(1)).await;
    daemon.hypervisor.os.lock().unwrap().mcp_asks = asks(8);
    start(&client).await;
    carries(&daemon.last_vm(), &[0, 8]).await;
    daemon.stop().await;
}
