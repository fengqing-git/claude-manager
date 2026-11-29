//! Renewing the Claude Manager sign-in over a slow network. The server rotates the refresh
//! token as it answers a renewal and ends the whole session when an old one comes back, so an
//! answer that arrives late must still be waited for and kept.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::sync::Arc;
use std::time::Duration;

use cm_client::Client;
use cm_daemon::Intervals;
use cm_daemon::auth::fake::FakeAccountServer;
use cm_platform::MemoryStore;
use cm_proto::{AuthState, UpdateProfile, method};
use common::membership::{self, EMAIL};
use common::{TestDaemon, fast_timing};
use jiff::SignedDuration;
use tempfile::TempDir;

const REFRESH: &str = "/v1/auth/refresh";
/// How long the server takes to answer a renewal it already made.
const LATE: Duration = Duration::from_millis(1500);

struct Setup {
    server: FakeAccountServer,
    daemon: TestDaemon,
    client: Client,
}

/// Nothing asks the server for anything on its own for an hour.
fn quiet() -> Intervals {
    let hour = Duration::from_secs(3600);
    Intervals {
        refresh: hour,
        retry: hour,
        deliveries: hour,
        ..membership::quick()
    }
}

/// Signed in to a server whose access tokens are always due for renewal (they last less than
/// the margin the daemon renews them by) and still hold when a late answer brings them.
async fn signed_in(intervals: Intervals) -> Setup {
    let server = FakeAccountServer::start().await;
    server.create_user(EMAIL);
    server.set_access_ttl(SignedDuration::from_secs(5));
    let daemon = membership::daemon_with_wrapped_secrets(
        TempDir::new().unwrap(),
        Arc::new(MemoryStore::new()),
        |secrets| secrets,
        &server,
        intervals,
        fast_timing(),
    )
    .await;
    let client = daemon.client().await;
    let status = membership::sign_in(&client, &server, EMAIL).await;
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    Setup {
        server,
        daemon,
        client,
    }
}

fn renewals(server: &FakeAccountServer) -> usize {
    server
        .requests()
        .iter()
        .filter(|request| request.path == REFRESH)
        .count()
}

/// A request the server answers only for whoever is signed in.
async fn ask_the_server(client: &Client) -> Result<cm_proto::AuthStatus, cm_proto::ApiError> {
    client
        .call::<method::ProfileUpdate>(UpdateProfile {
            username: "Zoe".into(),
        })
        .await
}

/// The server still takes the sign-in: it was never presented a refresh token it had replaced.
async fn still_signed_in(setup: Setup) {
    setup.server.delay_answers(REFRESH, None);
    let renewed = renewals(&setup.server);
    let answer = ask_the_server(&setup.client).await;
    assert!(answer.is_ok(), "the server refused the sign-in: {answer:?}");
    assert!(renewals(&setup.server) > renewed, "renewed again");
    let status = setup
        .client
        .call::<method::AuthStatusGet>(())
        .await
        .unwrap();
    assert_eq!(status.state, AuthState::SignedIn, "{status:?}");
    setup.daemon.stop().await;
}

#[tokio::test]
async fn a_renewal_answered_after_other_requests_would_give_up_is_kept() {
    let setup = signed_in(Intervals {
        request_limit: Duration::from_millis(500),
        renewal_limit: Duration::from_secs(10),
        ..quiet()
    })
    .await;
    setup.server.delay_answers(REFRESH, Some(LATE));
    let renewed = renewals(&setup.server);
    let answer = ask_the_server(&setup.client).await;
    assert!(renewals(&setup.server) > renewed, "never renewed");
    still_signed_in(setup).await;
    assert!(answer.is_ok(), "gave up on the renewal: {answer:?}");
}
