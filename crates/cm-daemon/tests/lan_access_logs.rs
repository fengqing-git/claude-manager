//! A LAN access change reaches the gateway of a running real account runtime (cm-instance on
//! its fake hypervisor) at once, as its log shows, and Linux keeps running. A file of its own,
//! because the log subscriber is process-wide.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::io::Write;
use std::sync::{Arc, Mutex};

use cm_proto::method;
use cm_proto::{InstancePatch, InstanceState, StartInstance, UpdateInstance};
use common::real::RealDaemon;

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

impl Captured {
    /// Lines that report a LAN access change for the account `id`.
    fn changes(&self, id: &str) -> Vec<String> {
        String::from_utf8_lossy(&self.0.lock().unwrap())
            .lines()
            .filter(|line| line.contains("changed the account's LAN access") && line.contains(id))
            .map(str::to_owned)
            .collect()
    }
}

#[tokio::test]
async fn a_change_reaches_the_running_accounts_gateway_at_once() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_env_filter("cm_daemon=info")
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    tracing::subscriber::set_global_default(subscriber).unwrap();

    let (daemon, client, ids) = RealDaemon::with_ready_accounts(&["Work"]).await;
    let id = ids[0];
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    let update = |enabled| UpdateInstance {
        id,
        patch: InstancePatch {
            lan_access: Some(enabled),
            ..InstancePatch::default()
        },
    };

    let view = client
        .call::<method::InstanceUpdate>(update(true))
        .await
        .unwrap();
    assert!(view.instance.lan_access);
    assert_eq!(view.status.state, InstanceState::Running);
    assert!(!view.status.pending_restart);
    let changes = captured.changes(&id.to_string());
    assert_eq!(changes.len(), 1, "{changes:?}");
    assert!(changes[0].contains("lan_access=true"), "{changes:?}");

    // Saving the same value again changes nothing in the gateway.
    client
        .call::<method::InstanceUpdate>(update(true))
        .await
        .unwrap();
    assert_eq!(captured.changes(&id.to_string()).len(), 1);

    let view = client
        .call::<method::InstanceUpdate>(update(false))
        .await
        .unwrap();
    assert!(!view.instance.lan_access);
    let changes = captured.changes(&id.to_string());
    assert_eq!(changes.len(), 2, "{changes:?}");
    assert!(changes[1].contains("lan_access=false"), "{changes:?}");
    assert_eq!(daemon.hypervisor.launches(), 1, "Linux was never restarted");
    assert!(!daemon.last_vm().is_stopped());
    daemon.stop().await;
}
