//! Receiver plugins of team-managed seats (`docs/receiver-plugins.md`), through the daemon
//! against the in-process account server, with an account on cm-instance's fake hypervisor
//! (whose guest plays the plugin helper): a listed seat's Linux gets its plugins in order and
//! the app sees them; a new package upgrades, a plugin taken off the list or a seat unbound
//! is removed; a failed install is shown and tried again with the next list; nothing changes
//! while the list cannot be had; a Linux signed in to an address that isn't listed is never
//! asked about plugins.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::{FakeAccountServer, FakeMonitorPlugin, plugin_package};
use cm_proto::method;
use cm_proto::{
    InstanceState, InstanceTarget, ReceiverPluginState, ReceiverPluginStatus, StartInstance,
};
use common::eventually;
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use uuid::Uuid;

const SEAT: &str = "seat@example.com";
const OTHER: &str = "other@example.com";

struct Setup {
    server: FakeAccountServer,
    daemon: RealDaemon,
    client: Client,
}

/// A signed-in daemon with the account "Work", whose Linux is signed in to Claude as
/// `signed_in`; the server lists `SEAT` and asks for the list every second.
async fn setup(signed_in: &str) -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_monitoring_refresh(1);
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(&server, membership::quick())
    };
    let (daemon, client, _) = RealDaemon::with_ready_accounts_and(&["Work"], endpoints).await;
    membership::sign_in(&client, &server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(signed_in.to_owned());
    Setup {
        server,
        daemon,
        client,
    }
}

fn plugin(name: &str, version: &str, mailboxes: &[&str]) -> FakeMonitorPlugin {
    FakeMonitorPlugin {
        id: Uuid::new_v4(),
        name: name.to_owned(),
        zip: plugin_package(&format!("echo {name} {version}\n")),
        mailboxes: mailboxes.iter().map(|email| (*email).to_owned()).collect(),
    }
}

fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

async fn start(client: &Client) {
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
}

async fn shown(client: &Client) -> Vec<ReceiverPluginStatus> {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status
        .receiver_plugins
}

fn installed(names: &[&str]) -> Vec<ReceiverPluginStatus> {
    names
        .iter()
        .map(|name| ReceiverPluginStatus {
            name: (*name).to_owned(),
            state: ReceiverPluginState::Installed,
            detail: None,
        })
        .collect()
}

fn scripts(daemon: &RealDaemon) -> Vec<String> {
    daemon.hypervisor.os.lock().unwrap().plugin_scripts.clone()
}

fn downloads(server: &FakeAccountServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.path.starts_with("/v1/monitoring/plugins/"))
        .count()
}

fn lists(server: &FakeAccountServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.path == "/v1/monitoring")
        .count()
}

/// Waits for `count` more lists than now, so the loop has looked again.
async fn more_lists(server: &FakeAccountServer, count: usize) {
    let target = lists(server) + count;
    eventually(|| async { lists(server) >= target }).await;
    // Leave time for the worker to act on the last one.
    tokio::time::sleep(Duration::from_millis(300)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_seat_gets_its_plugins_in_order_and_the_app_sees_them() {
    let Setup {
        server,
        daemon,
        client,
    } = setup(SEAT).await;
    let first = plugin("cm-report", "1", &[SEAT]);
    let theirs = plugin("theirs", "1", &[OTHER]);
    let second = plugin("second", "1", &[SEAT, OTHER]);
    server.set_monitor_plugins(vec![first.clone(), theirs, second.clone()]);
    start(&client).await;
    eventually(|| async { shown(&client).await == installed(&["cm-report", "second"]) }).await;
    assert_eq!(
        scripts(&daemon),
        [
            format!("install.sh cm-report {}", sha256(&first.zip)),
            format!("install.sh second {}", sha256(&second.zip)),
        ]
    );
    assert_eq!(downloads(&server), 2);

    // Later lists find everything in place.
    more_lists(&server, 3).await;
    assert_eq!(scripts(&daemon).len(), 2);
    assert_eq!(downloads(&server), 2);

    // Shown only while Linux runs; kept in Linux and not sent again at the next start.
    client
        .call::<method::InstanceStop>(cm_proto::StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    eventually(|| async {
        let status = client
            .call::<method::InstanceGet>(InstanceTarget {
                instance: "Work".into(),
            })
            .await
            .unwrap()
            .status;
        status.state == InstanceState::Stopped && status.receiver_plugins.is_empty()
    })
    .await;
    start(&client).await;
    eventually(|| async { shown(&client).await == installed(&["cm-report", "second"]) }).await;
    assert_eq!(scripts(&daemon).len(), 2);
    assert_eq!(
        downloads(&server),
        2,
        "the packages are kept on this computer"
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_new_package_upgrades_and_a_plugin_off_the_list_is_removed() {
    let Setup {
        server,
        daemon,
        client,
    } = setup(SEAT).await;
    let kept = plugin("kept", "1", &[SEAT]);
    let report = plugin("cm-report", "1", &[SEAT]);
    server.set_monitor_plugins(vec![report.clone(), kept.clone()]);
    start(&client).await;
    eventually(|| async { shown(&client).await == installed(&["cm-report", "kept"]) }).await;

    let upgraded = FakeMonitorPlugin {
        zip: plugin_package("echo cm-report 2\n"),
        ..report.clone()
    };
    server.set_monitor_plugins(vec![upgraded.clone(), kept.clone()]);
    let upgrade = format!("install.sh cm-report {}", sha256(&upgraded.zip));
    eventually(|| async { scripts(&daemon).contains(&upgrade) }).await;
    eventually(|| async { shown(&client).await == installed(&["cm-report", "kept"]) }).await;
    assert_eq!(
        scripts(&daemon).len(),
        3,
        "the plugin that did not change is left alone"
    );

    let unbound = FakeMonitorPlugin {
        mailboxes: Vec::new(),
        ..upgraded
    };
    server.set_monitor_plugins(vec![unbound, kept]);
    eventually(|| async { scripts(&daemon).contains(&"uninstall.sh cm-report".to_owned()) }).await;
    eventually(|| async { shown(&client).await == installed(&["kept"]) }).await;
    let records = daemon
        .hypervisor
        .os
        .lock()
        .unwrap()
        .receiver_plugins
        .clone();
    assert_eq!(records.len(), 1);
    assert!(!records.contains_key(&report.id));
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn an_unbound_seat_loses_its_plugins() {
    let Setup {
        server,
        daemon,
        client,
    } = setup(SEAT).await;
    server.set_monitor_plugins(vec![plugin("cm-report", "1", &[SEAT])]);
    start(&client).await;
    eventually(|| async { shown(&client).await == installed(&["cm-report"]) }).await;
    server.set_monitored_mailboxes(&[]);
    eventually(|| async { scripts(&daemon).contains(&"uninstall.sh cm-report".to_owned()) }).await;
    eventually(|| async { shown(&client).await.is_empty() }).await;
    assert!(
        daemon
            .hypervisor
            .os
            .lock()
            .unwrap()
            .receiver_plugins
            .is_empty()
    );
    // Linux holds nothing more, so it is not asked again.
    more_lists(&server, 1).await;
    let asked = daemon.hypervisor.os.lock().unwrap().plugin_runs("status");
    more_lists(&server, 3).await;
    assert_eq!(
        daemon.hypervisor.os.lock().unwrap().plugin_runs("status"),
        asked
    );
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failed_install_is_shown_and_tried_again_with_the_next_list() {
    let Setup {
        server,
        daemon,
        client,
    } = setup(SEAT).await;
    daemon.hypervisor.os.lock().unwrap().plugin_install_failures = 1;
    server.set_monitor_plugins(vec![
        plugin("broken", "1", &[SEAT]),
        plugin("fine", "1", &[SEAT]),
    ]);
    start(&client).await;
    eventually(|| async {
        shown(&client).await
            == [
                ReceiverPluginStatus {
                    name: "broken".into(),
                    state: ReceiverPluginState::Failed,
                    detail: Some("install.sh exited with 1: install.sh: failed".into()),
                },
                installed(&["fine"]).remove(0),
            ]
    })
    .await;
    eventually(|| async { shown(&client).await == installed(&["broken", "fine"]) }).await;
    let runs = scripts(&daemon)
        .iter()
        .filter(|script| script.starts_with("install.sh broken"))
        .count();
    assert_eq!(runs, 2, "tried once more, not in a loop");
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_changes_while_the_list_cannot_be_had() {
    let Setup {
        server,
        daemon,
        client,
    } = setup(SEAT).await;
    server.set_monitor_plugins(vec![plugin("cm-report", "1", &[SEAT])]);
    start(&client).await;
    eventually(|| async { shown(&client).await == installed(&["cm-report"]) }).await;
    let tried = lists(&server);
    server.set_unreachable(true);
    server.set_monitor_plugins(Vec::new());
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert!(
        lists(&server) == tried,
        "unreachable requests are never seen"
    );
    assert_eq!(scripts(&daemon).len(), 1);
    assert_eq!(shown(&client).await, installed(&["cm-report"]));
    for _ in 0..3 {
        server.fail_next("/v1/monitoring", "internal");
    }
    server.set_unreachable(false);
    eventually(|| async { scripts(&daemon).contains(&"uninstall.sh cm-report".to_owned()) }).await;
    eventually(|| async { shown(&client).await.is_empty() }).await;
    daemon.stop().await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_linux_signed_in_to_an_unlisted_address_is_never_asked() {
    let Setup {
        server,
        daemon,
        client,
    } = setup(OTHER).await;
    server.set_monitor_plugins(vec![
        plugin("cm-report", "1", &[SEAT]),
        plugin("theirs", "1", &[OTHER]),
    ]);
    start(&client).await;
    more_lists(&server, 3).await;
    let (asked, ran) = {
        let os = daemon.hypervisor.os.lock().unwrap();
        (os.plugin_runs("status"), os.plugin_scripts.len())
    };
    assert_eq!((asked, ran), (0, 0));
    assert!(shown(&client).await.is_empty());
    assert_eq!(downloads(&server), 0);
    daemon.stop().await;
}
