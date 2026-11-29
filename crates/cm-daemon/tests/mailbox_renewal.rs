//! Mailboxes due for renewal, through the daemon against the in-process account server, with
//! accounts on cm-instance's fake hypervisor: once the server says a seat's mailbox expires
//! soon, the account signed in to it (and no other) shows it in its status with the company's
//! wording; it is still shown after a restart while the server can't be reached, and goes as
//! soon as the server stops saying it (the mailbox was renewed).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_daemon::Endpoints;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_proto::{InstanceTarget, MailboxRenewal, StartInstance, method};
use common::eventually;
use common::membership::{self, EMAIL};
use common::real::{RealDaemon, exit_ip_service};
use jiff::SignedDuration;
use serde_json::json;

const SEAT: &str = "seat@example.com";

fn endpoints(server: &FakeAccountServer) -> Endpoints {
    Endpoints {
        exit_ip: exit_ip_service(),
        ..membership::endpoints(server, membership::quick())
    }
}

async fn renewal(client: &Client, name: &str) -> Option<MailboxRenewal> {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: name.into(),
        })
        .await
        .unwrap()
        .status
        .renewal
}

#[tokio::test(flavor = "multi_thread")]
async fn the_account_on_a_seat_due_for_renewal_shows_it_until_renewed() {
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
    let (daemon, client, _) =
        RealDaemon::with_ready_accounts_and(&["Work", "Home"], endpoints(&server)).await;
    membership::sign_in(&client, &server, EMAIL).await;
    daemon.hypervisor.os.lock().unwrap().signed_in_email = Some(" Seat@Example.com".into());
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();
    eventually(|| async {
        server
            .monitoring_reports()
            .iter()
            .any(|report| report.present == [SEAT.to_owned()])
    })
    .await;
    assert_eq!(renewal(&client, "Work").await, None, "nothing due yet");

    let expires = server.now() + SignedDuration::from_hours(2 * 24 + 1);
    server.set_mailbox_expiry(SEAT, Some(expires));
    eventually(|| async { renewal(&client, "Work").await.is_some() }).await;
    let shown = renewal(&client, "Work").await.unwrap();
    assert_eq!(
        shown,
        MailboxRenewal {
            email: SEAT.into(),
            expires_at: expires,
            expired: false,
            days_left: 2,
            interval_minutes: 45,
            title: Some("Expiring".into()),
            body: Some("{email} expires on {date} ({days} days left).".into()),
        }
    );
    assert_eq!(
        renewal(&client, "Home").await,
        None,
        "only the seat's account"
    );

    server.advance(SignedDuration::from_hours(3 * 24));
    eventually(|| async {
        renewal(&client, "Work")
            .await
            .is_some_and(|due| due.expired)
    })
    .await;
    assert_eq!(
        renewal(&client, "Work").await.unwrap().title.as_deref(),
        Some("Expired")
    );

    // What the server last said is kept: shown again after a restart while it is away.
    server.set_unreachable(true);
    let daemon = daemon.restart(endpoints(&server)).await;
    let client = daemon.client().await;
    eventually(|| async {
        renewal(&client, "Work")
            .await
            .is_some_and(|due| due.expired)
    })
    .await;
    assert_eq!(renewal(&client, "Home").await, None);

    // Renewed: the server no longer lists the seat as due.
    server.set_mailbox_expiry(SEAT, None);
    server.set_unreachable(false);
    eventually(|| async { renewal(&client, "Work").await.is_none() }).await;
    daemon.stop().await;
}
