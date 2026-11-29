//! Claude Code's sign-in ending inside an account's Linux, through the daemon with the account
//! on cm-instance's fake hypervisor, whose guest answers the sign-in script: the account's
//! status still names the Claude account and says its sign-in ended, and no longer once Linux
//! is signed in again (`docs/delegation.md`〈帳號暫不接單〉).
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use cm_client::Client;
use cm_proto::{InstanceStatus, InstanceTarget, StartInstance, StopInstance, method};
use common::eventually;
use common::real::RealDaemon;

const SEAT: &str = "seat@example.com";

async fn status(client: &Client) -> InstanceStatus {
    client
        .call::<method::InstanceGet>(InstanceTarget {
            instance: "Work".into(),
        })
        .await
        .unwrap()
        .status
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

#[tokio::test]
async fn an_ended_sign_in_shows_beside_the_account_until_it_is_signed_in_again() {
    let (daemon, client, _) = RealDaemon::with_ready_accounts(&["Work"]).await;
    {
        let mut os = daemon.hypervisor.os.lock().unwrap();
        os.signed_in_email = Some(SEAT.to_owned());
        os.has_login_ended = true;
    }
    start(&client).await;
    eventually(|| async { status(&client).await.sign_in_ended }).await;
    assert_eq!(
        status(&client).await.signed_in_as.as_deref(),
        Some(SEAT),
        "the account is still named"
    );

    // Stopped, it still needs signing in again: nothing in Linux changed.
    stop(&client).await;
    assert!(status(&client).await.sign_in_ended);

    // Signed in again, the next read says so.
    daemon.hypervisor.os.lock().unwrap().has_login_ended = false;
    start(&client).await;
    eventually(|| async {
        let status = status(&client).await;
        !status.sign_in_ended && status.signed_in_as.as_deref() == Some(SEAT)
    })
    .await;
    daemon.stop().await;
}
