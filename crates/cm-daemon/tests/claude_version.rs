//! A team-managed seat's Claude Code version, through the daemon against the in-process
//! account server, with the account on cm-instance's fake hypervisor: the version
//! `claude --version` prints in its Linux goes to the server with a report once, not with
//! every heartbeat, and again when it changed; a version the server wouldn't keep is never
//! sent; entries only ever name seats in `present`. A server from before `claude` gets the
//! reports without it after one refusal. The ten-minute resend is in `monitoring::versions`'s
//! unit tests.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::{FakeAccountServer, FakeClaudeVersion};
use cm_proto::method;
use cm_proto::{StartInstance, StopInstance};
use common::eventually;
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use serde_json::{Value, json};

const SEAT: &str = "seat@example.com";
const EVENTS: &str = "/v1/monitoring/events";

/// A signed-in daemon with the account "Work", whose Linux is signed in to Claude as the
/// listed `SEAT` and whose `claude --version` prints `version`.
async fn setup(version: &str) -> (FakeAccountServer, RealDaemon, Client) {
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
    set_version(&daemon, version);
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    (server, daemon, client)
}

fn set_version(daemon: &RealDaemon, version: &str) {
    daemon.hypervisor.os.lock().unwrap().claude_version = Some(version.to_owned());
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

async fn stop(client: &Client) {
    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
}

/// Every `claude` entry the server got, in order.
fn sent(server: &FakeAccountServer) -> Vec<Value> {
    server
        .monitoring_reports()
        .into_iter()
        .flat_map(|report| report.claude)
        .collect()
}

/// Reports the server refused: every try, less the reports it took.
fn refused_reports(server: &FakeAccountServer) -> usize {
    let tries = server
        .requests()
        .iter()
        .filter(|request| request.path == EVENTS)
        .count();
    tries - server.monitoring_reports().len()
}

fn has_started(server: &FakeAccountServer) -> bool {
    server
        .monitoring_reports()
        .iter()
        .any(|report| report.types().iter().any(|kind| kind == "vm.started"))
}

fn heartbeats(server: &FakeAccountServer) -> usize {
    server
        .monitoring_reports()
        .iter()
        .filter(|report| report.present == [SEAT.to_owned()])
        .count()
}

#[tokio::test]
async fn the_version_goes_once_and_again_when_it_changes() {
    let (server, daemon, client) = setup("2.1.327 (Claude Code)").await;
    start(&client).await;
    eventually(|| async { server.claude_version(SEAT).is_some() }).await;
    assert_eq!(
        server.claude_version(SEAT),
        Some(FakeClaudeVersion {
            version: "2.1.327".into(),
            seen: 1,
        })
    );
    assert_eq!(
        sent(&server),
        [json!({"email": SEAT, "version": "2.1.327"})],
        "the bare version, the address as listed"
    );

    // Heartbeats go every 300 ms here; the version doesn't go with them.
    let before = heartbeats(&server);
    eventually(|| async { heartbeats(&server) >= before + 3 }).await;
    assert_eq!(sent(&server).len(), 1);

    // Claude Code updated itself: the new version, read when Linux starts again, goes at once.
    stop(&client).await;
    set_version(&daemon, "2.1.330 (Claude Code)");
    start(&client).await;
    eventually(|| async {
        server
            .claude_version(SEAT)
            .is_some_and(|known| known.version == "2.1.330")
    })
    .await;
    assert_eq!(server.claude_version(SEAT).unwrap().seen, 2);
    assert!(
        server.monitoring_reports().iter().all(|report| {
            report.claude.len() <= report.present.len()
                && report.claude.iter().all(|entry| {
                    report
                        .present
                        .contains(&entry["email"].as_str().unwrap().to_owned())
                })
        }),
        "only seats in present, never more entries than seats"
    );
    assert_eq!(refused_reports(&server), 0);
    daemon.stop().await;
}

#[tokio::test]
async fn a_version_the_server_would_not_keep_is_never_sent() {
    let (server, daemon, client) = setup("v2.1.327 (Claude Code)").await;
    start(&client).await;
    eventually(|| async { heartbeats(&server) >= 3 }).await;
    // Long enough for several more heartbeats.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert!(sent(&server).is_empty());
    assert_eq!(server.claude_version(SEAT), None);
    assert!(
        server
            .monitoring_reports()
            .iter()
            .all(|report| !report.body.contains("\"claude\"")),
        "the requests are complete without it, and never carry a null version"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn a_server_from_before_versions_gets_the_reports_without_them() {
    let (server, daemon, client) = setup("2.1.327 (Claude Code)").await;
    server.set_monitoring_takes_claude(false);
    start(&client).await;
    eventually(|| async { refused_reports(&server) == 1 && has_started(&server) }).await;

    // The same report went again without them, and later ones never carry them.
    let before = heartbeats(&server);
    eventually(|| async { heartbeats(&server) >= before + 3 }).await;
    eventually(|| async { refused_reports(&server) == 1 }).await;
    assert!(
        server
            .monitoring_reports()
            .iter()
            .all(|report| !report.body.contains("\"claude\"")),
        "{:?}",
        server.monitoring_reports()
    );
    assert_eq!(server.claude_version(SEAT), None);
    daemon.stop().await;
}

#[tokio::test]
async fn a_refused_report_without_versions_leaves_them_on() {
    let (server, daemon, client) = setup("2.1.327 (Claude Code)").await;
    start(&client).await;
    eventually(|| async { server.claude_version(SEAT).is_some() }).await;
    server.fail_next(EVENTS, "invalid_request");
    let before = heartbeats(&server);
    eventually(|| async { refused_reports(&server) == 1 && heartbeats(&server) >= before + 3 })
        .await;
    assert_eq!(sent(&server).len(), 1, "no retry carried them");

    stop(&client).await;
    set_version(&daemon, "2.1.330 (Claude Code)");
    start(&client).await;
    eventually(|| async {
        server
            .claude_version(SEAT)
            .is_some_and(|known| known.version == "2.1.330")
    })
    .await;
    eventually(|| async { refused_reports(&server) == 1 }).await;
    daemon.stop().await;
}
