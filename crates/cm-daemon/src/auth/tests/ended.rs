//! When the server ends the sign-in on its own, the sign-in screen says why and that the
//! phones paired here were signed out with it, until someone signs in again.

use std::time::Duration;

use cm_proto::{AuthState, SignInEndReason, SignInEnded};
use cm_store::RemotePhoneRecord;
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

use super::super::Intervals;
use super::{EMAIL, REFRESH, Setup, intervals, sign_in, signed_in, signed_in_with};

fn phone(id: &str) -> RemotePhoneRecord {
    let now = Timestamp::now();
    RemotePhoneRecord {
        phone: id.to_owned(),
        device_id: "10000000-0000-4000-8000-000000000001".to_owned(),
        name: "iPhone".to_owned(),
        platform: "ios".to_owned(),
        app_version: "1.0.3".to_owned(),
        paired_at: now,
        confirmed_at: Some(now),
        last_seen_at: now,
        can_answer: true,
        can_full_access: false,
        can_start_stop: false,
        can_terminal: false,
        features: Vec::new(),
        notify_needs_you: true,
        notify_finished: true,
        notify_failed: true,
        notify_detailed: false,
        notify_quota_reached: true,
        notify_quota_restored: false,
        language: None,
        push_state: "unknown".to_owned(),
        is_signed_out: false,
    }
}

async fn pair_phones(setup: &Setup, count: u8) {
    for index in 1..=count {
        let record = phone(&format!("00000000-0000-4000-8000-00000000000{index}"));
        setup
            .store
            .call(move |store| store.save_remote_phone(&record))
            .await
            .unwrap();
    }
}

#[tokio::test]
async fn a_token_back_too_late_signs_out_and_says_why_and_which_phones_went_with_it() {
    let setup = signed_in_with(Intervals {
        renewal_limit: Duration::from_secs(1),
        ..intervals()
    })
    .await;
    pair_phones(&setup, 2).await;
    // A renewal's answer was lost, and its token came back after the server's grace.
    setup
        .server
        .delay_answers(REFRESH, Some(Duration::from_secs(5)));
    setup.remote.access(None).await.unwrap_err();
    setup.server.delay_answers(REFRESH, None);
    setup.server.advance(SignedDuration::from_mins(6));
    let refused = setup.remote.access(None).await.unwrap_err();
    assert_eq!(refused.code, cm_proto::ErrorCode::AuthRequired);

    let ended = SignInEnded {
        reason: SignInEndReason::RefreshReuse,
        phones: 2,
    };
    let status = setup.remote.status();
    assert_eq!(status.state, AuthState::SignedOut);
    assert_eq!(status.ended, Some(ended));
    // Started again, the daemon still says it.
    assert_eq!(setup.reopen().await.status().ended, Some(ended));
}

#[tokio::test]
async fn an_administrator_ending_it_says_so_and_signing_in_again_forgets_it() {
    let setup = signed_in().await;
    setup.server.revoke_sessions(EMAIL);
    setup.remote.access(None).await.unwrap_err();
    assert_eq!(
        setup.remote.status().ended,
        Some(SignInEnded {
            reason: SignInEndReason::Admin,
            phones: 0,
        })
    );

    sign_in(&setup.remote, &setup.server).await;
    assert_eq!(setup.remote.status().ended, None);
    // Signing out here is no news to tell.
    setup.remote.logout().await;
    let status = setup.remote.status();
    assert_eq!(status.state, AuthState::SignedOut);
    assert_eq!(status.ended, None);
    assert_eq!(setup.reopen().await.status().ended, None);
}
