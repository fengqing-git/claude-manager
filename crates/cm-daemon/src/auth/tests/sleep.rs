//! Renewals around sleep. The server rotates the refresh token as it answers, so an answer lost
//! to sleep leaves this computer holding a token the server replaced; it takes that token back
//! from its own device only for a while. On 2026-12-08 a renewal's 90-second limit counted only
//! the time awake, the Mac slept and woke for 20 minutes before it gave up, and the token sent
//! then ended the session.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::ErrorCode;
use pretty_assertions::assert_eq;

use super::{REFRESH, intervals, signed_in, signed_in_with, until};

/// How long a test waits for a renewal that should be done: far less than its limit.
const PROMPTLY: Duration = Duration::from_secs(10);

#[tokio::test]
async fn a_renewal_cut_off_by_sleep_goes_again_with_the_same_token_on_waking() {
    let setup = signed_in().await;
    let before = setup.renewals();
    let kept = setup.kept();
    // The server takes the renewal, but its answer never makes it back before the computer
    // sleeps.
    setup
        .server
        .delay_answers(REFRESH, Some(Duration::from_secs(600)));
    let remote = Arc::clone(&setup.remote);
    let renewal = tokio::spawn(async move { remote.access(None).await });
    until(|| setup.renewals() == before + 1).await;
    setup.server.delay_answers(REFRESH, None);
    assert_eq!(setup.kept(), kept, "replaced without an answer");

    // Twenty minutes asleep, though hardly any time awake: the renewal's limit has not run out
    // on the time awake.
    setup.clock.sleep_for(Duration::from_secs(20 * 60));
    setup.remote.woke();
    let renewed = tokio::time::timeout(PROMPTLY, renewal)
        .await
        .expect("waited for the limit instead of sending again on waking")
        .unwrap();
    assert!(renewed.is_ok(), "{renewed:?}");
    assert_eq!(setup.renewals(), before + 2);
    // The server took the old token back from this device and answered: that answer is kept.
    assert_ne!(setup.kept(), kept);
    assert!(setup.remote.is_signed_in());
}

#[tokio::test]
async fn the_renewal_limit_counts_the_time_asleep_even_when_the_wake_goes_unheard() {
    let setup = signed_in().await;
    let before = setup.renewals();
    setup
        .server
        .delay_answers(REFRESH, Some(Duration::from_secs(600)));
    let remote = Arc::clone(&setup.remote);
    let renewal = tokio::spawn(async move { remote.access(None).await });
    until(|| setup.renewals() == before + 1).await;
    setup.server.delay_answers(REFRESH, None);
    // No word from the system: only the time of day says the computer slept.
    setup.clock.sleep_for(Duration::from_secs(20 * 60));
    let renewed = tokio::time::timeout(PROMPTLY, renewal)
        .await
        .expect("waited for the limit on the time awake")
        .unwrap();
    assert!(renewed.is_ok(), "{renewed:?}");
    assert_eq!(setup.renewals(), before + 2);
    // The server was asked whether it answers at all before the renewal went again.
    let requests = setup.requests();
    let resent = requests.iter().rposition(|path| path == REFRESH).unwrap();
    assert!(
        requests[..resent]
            .iter()
            .rev()
            .take_while(|path| *path != REFRESH)
            .any(|path| path == "/healthz"),
        "{requests:?}"
    );
    assert!(setup.remote.is_signed_in());
}

#[tokio::test]
async fn no_renewal_starts_while_the_computer_goes_to_sleep() {
    let setup = signed_in().await;
    let before = setup.renewals();
    let kept = setup.kept();
    setup.remote.will_sleep().await;
    let refused = setup.remote.access(None).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::ServerUnreachable);
    assert_eq!(setup.renewals(), before, "renewed on the way to sleep");
    assert_eq!(setup.kept(), kept);
    assert!(setup.remote.is_signed_in());

    // Awake again, the server is asked first, then the renewal goes.
    setup.remote.woke();
    let asked = setup.requests().len();
    setup.remote.access(None).await.unwrap();
    assert_eq!(setup.requests()[asked..], ["/healthz", REFRESH]);
}

#[tokio::test]
async fn after_waking_a_renewal_waits_for_the_network_to_come_back() {
    let setup = signed_in().await;
    let before = setup.renewals();
    setup.remote.will_sleep().await;
    setup.server.set_unreachable(true);
    setup.remote.woke();
    let remote = Arc::clone(&setup.remote);
    let renewal = tokio::spawn(async move { remote.access(None).await });
    // A renewal sent now could reach the server and lose its answer as the network settles.
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert!(!renewal.is_finished(), "gave up, or sent it into the void");
    setup.server.set_unreachable(false);
    let renewed = tokio::time::timeout(PROMPTLY, renewal)
        .await
        .expect("still waiting once the server answers")
        .unwrap();
    assert!(renewed.is_ok(), "{renewed:?}");
    assert_eq!(setup.renewals(), before + 1);
}

#[tokio::test]
async fn a_renewal_never_answered_keeps_the_sign_in_held_and_sends_it_again() {
    let setup = signed_in_with(super::super::Intervals {
        renewal_limit: Duration::from_secs(1),
        ..intervals()
    })
    .await;
    let before = setup.renewals();
    let kept = setup.kept();
    setup
        .server
        .delay_answers(REFRESH, Some(Duration::from_secs(5)));
    let lost = setup.remote.access(None).await.unwrap_err();
    assert_eq!(lost.code, ErrorCode::ServerUnreachable);
    assert_eq!(setup.kept(), kept, "replaced without an answer");
    setup.server.delay_answers(REFRESH, None);
    // The same token goes again; the server takes it back from this device.
    setup.remote.access(None).await.unwrap();
    assert_eq!(setup.renewals(), before + 2);
    assert_ne!(setup.kept(), kept);
    assert!(setup.remote.is_signed_in());
}
