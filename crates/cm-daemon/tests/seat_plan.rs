//! A team-managed seat's Claude plan, through the daemon against the in-process account
//! server, with the account on cm-instance's fake hypervisor: the plan Claude Code records
//! beside the sign-in goes to the server with a report once, not with every heartbeat, and
//! again when it changed; a CLI that records no plan sends none; the app never shows it.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::Duration;

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::{FakeAccountServer, FakeSeatPlan};
use cm_proto::method;
use cm_proto::{InstanceTarget, StartInstance, StopInstance};
use common::eventually;
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use serde_json::{Value, json};

const SEAT: &str = "seat@example.com";

struct Setup {
    server: FakeAccountServer,
    daemon: RealDaemon,
    client: Client,
}

/// A signed-in daemon with the account "Work", whose Linux is signed in to Claude as the
/// listed `SEAT` with `plan` beside it.
async fn setup(plan: Value) -> Setup {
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
    set_plan(&daemon, plan);
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.to_owned());
    Setup {
        server,
        daemon,
        client,
    }
}

fn set_plan(daemon: &RealDaemon, plan: Value) {
    daemon.hypervisor.os.lock().unwrap().signed_in_plan = plan.as_object().unwrap().clone();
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

/// Every `plans` entry the server got, in order.
fn plans_sent(server: &FakeAccountServer) -> Vec<Value> {
    server
        .monitoring_reports()
        .into_iter()
        .flat_map(|report| report.plans)
        .collect()
}

fn heartbeats(server: &FakeAccountServer) -> usize {
    server
        .monitoring_reports()
        .iter()
        .filter(|report| report.present == [SEAT.to_owned()])
        .count()
}

#[tokio::test]
async fn the_plan_goes_once_and_again_when_it_changes() {
    let Setup {
        server,
        daemon,
        client,
    } = setup(json!({
        "planDisplayName": "Team",
        "seatTier": "team_standard",
        "billingType": 5,
        "organizationRateLimitTier": "default_claude_max_5x",
    }))
    .await;
    start(&client).await;
    eventually(|| async { server.seat_plan(SEAT).is_some() }).await;
    assert_eq!(
        server.seat_plan(SEAT),
        Some(FakeSeatPlan {
            name: Some("Team".into()),
            seat_tier: Some("team_standard".into()),
            billing_type: None,
            rate_tier: Some("default_claude_max_5x".into()),
            seen: 1,
        })
    );
    assert_eq!(
        plans_sent(&server),
        [json!({
            "email": SEAT,
            "name": "Team",
            "seatTier": "team_standard",
            "rateTier": "default_claude_max_5x",
        })],
        "only string values, the address as listed"
    );

    // Heartbeats go every 300 ms here; the plan doesn't go with them.
    let before = heartbeats(&server);
    eventually(|| async { heartbeats(&server) >= before + 3 }).await;
    assert_eq!(plans_sent(&server).len(), 1);

    let status = client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap();
    let shown = serde_json::to_string(&status).unwrap();
    assert!(!shown.contains("team_standard"), "{shown}");

    // A new plan, read when Linux starts again, goes at once.
    stop(&client).await;
    set_plan(
        &daemon,
        json!({"planDisplayName": "Team", "seatTier": "team_premium"}),
    );
    start(&client).await;
    eventually(|| async {
        server
            .seat_plan(SEAT)
            .is_some_and(|plan| plan.seat_tier.as_deref() == Some("team_premium"))
    })
    .await;
    assert_eq!(server.seat_plan(SEAT).unwrap().seen, 2);
    assert_eq!(plans_sent(&server).len(), 2);
    assert!(
        server
            .monitoring_reports()
            .iter()
            .all(|report| report.plans.len() <= report.present.len()),
        "never more entries than seats"
    );
    daemon.stop().await;
}

#[tokio::test]
async fn a_cli_that_records_no_plan_sends_none() {
    let Setup {
        server,
        daemon,
        client,
    } = setup(json!({})).await;
    start(&client).await;
    eventually(|| async { heartbeats(&server) >= 3 }).await;
    // Long enough for several more heartbeats.
    tokio::time::sleep(Duration::from_millis(1000)).await;
    assert!(plans_sent(&server).is_empty());
    assert_eq!(server.seat_plan(SEAT), None);
    assert!(
        server
            .monitoring_reports()
            .iter()
            .all(|report| !report.body.contains("plans")),
        "the requests are complete without it"
    );
    daemon.stop().await;
}
