//! The renewal reminder inside Claude Code, through the daemon against the in-process account
//! server, with the account on cm-instance's fake hypervisor (whose guest keeps the user's
//! `renewal.json`): what the account's status shows as `renewal` is written into its Linux
//! while it runs, follows each change, waits for the next start while Linux is off, and is
//! removed when the seat is renewed or no longer monitored.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_proto::{StartInstance, StopInstance, method};
use common::eventually;
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use jiff::SignedDuration;
use serde_json::{Value, json};

const SEAT: &str = "seat@example.com";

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

/// The user's `renewal.json` in the account's Linux, parsed.
fn reminder(daemon: &RealDaemon) -> Option<Value> {
    let os = daemon.hypervisor.os.lock().unwrap();
    os.renewal_reminder
        .as_deref()
        .map(|text| serde_json::from_str(text).unwrap())
}

fn writes(daemon: &RealDaemon) -> usize {
    daemon.hypervisor.os.lock().unwrap().monitor_runs("renewal")
}

#[tokio::test(flavor = "multi_thread")]
async fn the_reminder_follows_the_status_into_linux_and_leaves_with_it() {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_monitored_mailboxes(&[SEAT]);
    server.set_monitoring_refresh(1);
    server.set_mailbox_reminder(json!({
        "intervalMinutes": 45,
        "title": "Expiring",
        "body": "{email} expires on {date} ({days} days left).",
        "expiredTitle": "Expired",
        "expiredBody": "{email} expired on {date}.",
    }));
    let endpoints = Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(&server, membership::quick())
    };
    let (daemon, client, _) = RealDaemon::with_ready_accounts_and(&["Work"], endpoints).await;
    membership::sign_in(&client, &server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(SEAT.into());
    // A file the disk kept from an earlier start, no longer due.
    daemon.hypervisor.os.lock().unwrap().renewal_reminder = Some(r#"{"v":1}"#.into());
    start(&client).await;
    eventually(|| async { writes(&daemon) >= 1 }).await;
    assert_eq!(
        reminder(&daemon),
        None,
        "the stale file goes once Linux is up"
    );

    let expires = server.now() + SignedDuration::from_hours(2 * 24 + 1);
    server.set_mailbox_expiry(SEAT, Some(expires));
    eventually(|| async { reminder(&daemon).is_some() }).await;
    let written = reminder(&daemon).unwrap();
    let language = written["language"].as_str().unwrap().to_owned();
    assert!(["en", "zh-TW", "zh-CN", "ja"].contains(&language.as_str()));
    assert_eq!(
        written,
        json!({
            "v": 1,
            "email": SEAT,
            "expiresAt": expires.to_string(),
            "expired": false,
            "daysLeft": 2,
            "intervalMinutes": 45,
            "title": "Expiring",
            "body": "{email} expires on {date} ({days} days left).",
            "language": language,
        })
    );

    server.advance(SignedDuration::from_hours(3 * 24));
    eventually(|| async { reminder(&daemon).is_some_and(|file| file["expired"] == true) }).await;
    assert_eq!(reminder(&daemon).unwrap()["title"], "Expired");

    // Renewed: the file goes.
    server.set_mailbox_expiry(SEAT, None);
    eventually(|| async { reminder(&daemon).is_none() }).await;

    // Due again while Linux is off: written at the next start.
    stop(&client).await;
    let stopped = writes(&daemon);
    server.set_mailbox_expiry(
        SEAT,
        Some(server.now() + SignedDuration::from_hours(24 + 1)),
    );
    // Long enough for the server to say so several times.
    tokio::time::sleep(std::time::Duration::from_millis(800)).await;
    assert_eq!(
        writes(&daemon),
        stopped,
        "nothing runs in a Linux that is off"
    );
    assert_eq!(reminder(&daemon), None);
    start(&client).await;
    eventually(|| async { reminder(&daemon).is_some_and(|file| file["daysLeft"] == 1) }).await;

    // No longer monitored: removing the hook takes the file with it.
    server.set_monitored_mailboxes(&[]);
    eventually(|| async { reminder(&daemon).is_none() }).await;
    let removed = writes(&daemon);
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    assert_eq!(
        writes(&daemon),
        removed,
        "an account that isn't monitored is left alone"
    );
    daemon.stop().await;
}
