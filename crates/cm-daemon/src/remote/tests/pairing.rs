//! Adding a phone, step by step, and every way it is refused.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{ErrorCode, PairingView, PhonePlatform};
use cm_remote::{
    PairingInvite, PairingOffer, PairingRefusalReason, PairingRequest, PhoneHello, Platform,
    ProtocolVersions, WireMessage,
};

use crate::remote::secrets::Pairings;
use crate::remote::testing::phone::{FakePhone, NAME, Refusal, is_reply, refusal};
use crate::remote::testing::relay::RelayConn;
use crate::remote::testing::secrets::FlakyKeychain;
use crate::remote::testing::server::SERVER;
use crate::remote::testing::{self, Harness, Options};

/// The next refusal; the replies to requests the computer took come first.
async fn refused(conn: &mut RelayConn) -> Option<Refusal> {
    loop {
        let (_, payload) = conn.next_data().await;
        if !is_reply(&payload) {
            return refusal(&payload);
        }
    }
}

/// A request made with a secret of its own: what someone guessing would send.
fn guessed(qr: &str, phone: &FakePhone) -> Vec<u8> {
    let invite = PairingInvite::decode(qr, &[SERVER]).unwrap();
    let offer = PairingOffer::new(invite.offer().computer_key()).unwrap();
    let hello = PhoneHello {
        device_name: "Guess".to_owned(),
        platform: Platform::Android,
        app_version: "1".to_owned(),
        protocol_versions: ProtocolVersions::new(&[1]).unwrap(),
    };
    let (_, message) = PairingRequest::start(&phone.keys, &offer, &hello).unwrap();
    WireMessage::PairingRequest(&message).encode()
}

async fn stored(harness: &Harness) -> Option<Pairings> {
    let bytes = harness.secrets.pairings().unwrap()?;
    Some(Pairings::decode(&bytes).unwrap())
}

#[tokio::test(start_paused = true)]
async fn pairs_a_phone_and_confirms_it_with_its_first_session() {
    let mut harness = Harness::start().await;
    let (qr, mut conn) = harness.begin().await;
    let status = harness.status().await;
    let Some(PairingView::Waiting { expires_at }) = status.pairing else {
        panic!("waiting: {:?}", status.pairing);
    };
    assert!(expires_at <= jiff::Timestamp::now() + jiff::SignedDuration::from_secs(121));
    assert!(harness.next_pairing().await == PairingView::Waiting { expires_at });

    let mut phone = FakePhone::new(1);
    conn.deliver(phone.device, &phone.scan(&qr, SERVER)).await;
    // The computer replies at once, before the person decides: then both show the digits.
    Harness::reply(&mut conn, &mut phone).await;
    let PairingView::Requested {
        name,
        platform,
        app_version,
        check,
        ..
    } = harness.next_pairing().await
    else {
        panic!("requested");
    };
    assert_eq!(name.as_str(), NAME);
    assert_eq!(platform, PhonePlatform::Ios);
    assert_eq!(app_version, "1.0.3");
    assert_eq!(check, format!("{:06}", phone.confirmation_code().value()));
    harness.until(|_| harness.server.deleted_codes() == 1).await;

    let view = harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap();
    let PairingView::Paired { phone: id, .. } = view else {
        panic!("paired: {view:?}");
    };
    let (_, sealed) = conn.next_data().await;
    let grant = phone.finish_pairing(&sealed);
    assert_eq!(grant.computer_name, "Studio 的 Mac");
    assert_eq!(grant.protocol_version, 1);

    let pairings = stored(&harness).await.unwrap();
    let keys = &pairings.phones[&id.parse().unwrap()];
    assert_eq!(keys.device, phone.device);
    assert_eq!(keys.public_key, phone.keys.public());
    assert_eq!(keys.push.current().as_bytes(), grant.push_key.as_bytes());
    assert_eq!((keys.wire_floor, keys.protocol_floor), (1, 1));
    assert_eq!(grant.computer_id, pairings.computer_id);

    let status = harness.status().await;
    let paired = &status.phones[0];
    assert_eq!(
        (paired.id.as_str(), paired.name.as_str()),
        (id.as_str(), NAME)
    );
    assert!(paired.can_answer && !paired.can_use_full_access && !paired.is_connected);
    let rows = harness
        .store
        .call(|store| store.remote_phones())
        .await
        .unwrap();
    assert!(rows[0].confirmed_at.is_none());

    harness.connect(&mut conn, &mut phone).await;
    harness.until(|status| status.phones[0].is_connected).await;
    let rows = harness
        .store
        .call(|store| store.remote_phones())
        .await
        .unwrap();
    assert!(rows[0].confirmed_at.is_some());
    let described = harness
        .call(
            &mut conn,
            &mut phone,
            "computer.get",
            r#"{"chat":{"protocol":1}}"#,
        )
        .await;
    let body = String::from_utf8(described.result.unwrap().to_vec()).unwrap();
    assert!(body.contains("\"name\":\"Studio\""), "{body}");
    let refused = harness
        .call(&mut conn, &mut phone, "chat.list", r#"{}"#)
        .await;
    assert!(refused.result.is_err());

    let activity = harness.remote.activity(id, 50).await.unwrap();
    let actions: Vec<_> = activity.iter().map(|entry| entry.action).collect();
    assert_eq!(
        actions,
        [
            cm_proto::RemoteAction::SessionStarted,
            cm_proto::RemoteAction::Paired
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn a_request_after_the_offer_ended_is_refused_as_expired() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut first = FakePhone::new(1);
    harness.pair(&mut conn, &mut first).await;
    let qr = harness.remote.begin_pairing(testing::APP).await.unwrap();
    harness.remote.cancel_pairing().await.unwrap();
    let mut late = FakePhone::new(2);
    conn.deliver(late.device, &late.scan(qr.qr.expose(), SERVER))
        .await;
    assert_eq!(
        refused(&mut conn).await,
        Some(Refusal::Pairing(PairingRefusalReason::Expired))
    );
}

#[tokio::test(start_paused = true)]
async fn ten_bad_requests_void_the_offer() {
    let mut harness = Harness::start().await;
    let (mut conn, _paired) = harness.paired().await;
    let qr = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap()
        .qr
        .expose()
        .to_owned();
    for device in 0..10 {
        // Each from a device of its own, so the per-device rate does not drop them first.
        let phone = FakePhone::new(10 + device);
        conn.deliver(phone.device, &guessed(&qr, &phone)).await;
        assert_eq!(
            refused(&mut conn).await,
            Some(Refusal::Pairing(PairingRefusalReason::Invalid))
        );
    }
    harness
        .until(|status| status.pairing == Some(PairingView::Expired))
        .await;
    let mut real = FakePhone::new(2);
    conn.deliver(real.device, &real.scan(&qr, SERVER)).await;
    assert_eq!(
        refused(&mut conn).await,
        Some(Refusal::Pairing(PairingRefusalReason::Expired))
    );
}

#[tokio::test(start_paused = true)]
async fn two_phones_with_one_code_are_both_refused() {
    let mut harness = Harness::start().await;
    let (qr, mut conn) = harness.begin().await;
    let mut first = FakePhone::new(1);
    let mut second = FakePhone::new(2);
    conn.deliver(first.device, &first.scan(&qr, SERVER)).await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
    conn.deliver(second.device, &second.scan(&qr, SERVER)).await;
    let mut refusals = Vec::new();
    while refusals.len() < 2 {
        let (to, payload) = conn.next_data().await;
        if !is_reply(&payload) {
            refusals.push((to, refusal(&payload)));
        }
    }
    refusals.sort_by_key(|(to, _)| *to.as_bytes());
    let expired = Some(Refusal::Pairing(PairingRefusalReason::Expired));
    assert_eq!(
        refusals,
        [
            (first.device, expired),
            (
                second.device,
                Some(Refusal::Pairing(PairingRefusalReason::Expired))
            )
        ]
    );
    assert_eq!(harness.status().await.pairing, Some(PairingView::Conflict));
    let error = harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

#[tokio::test(start_paused = true)]
async fn declining_cancelling_and_waiting_too_long_refuse_the_phone() {
    let mut harness = Harness::start().await;
    let (mut conn, _paired) = harness.paired().await;
    let qr = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap()
        .qr
        .expose()
        .to_owned();
    let mut phone = FakePhone::new(3);
    conn.deliver(phone.device, &phone.scan(&qr, SERVER)).await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
    assert_eq!(
        harness
            .remote
            .answer_pairing(testing::refuse(), testing::APP)
            .await
            .unwrap(),
        PairingView::Refused
    );
    assert_eq!(
        refused(&mut conn).await,
        Some(Refusal::Pairing(PairingRefusalReason::Declined))
    );
    assert_eq!(stored(&harness).await.unwrap().phones.len(), 1);

    let qr = harness.remote.begin_pairing(testing::APP).await.unwrap();
    conn.deliver(phone.device, &phone.scan(qr.qr.expose(), SERVER))
        .await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
    harness.remote.cancel_pairing().await.unwrap();
    assert_eq!(
        refused(&mut conn).await,
        Some(Refusal::Pairing(PairingRefusalReason::Declined))
    );
    assert!(harness.status().await.pairing.is_none());

    let qr = harness.remote.begin_pairing(testing::APP).await.unwrap();
    conn.deliver(phone.device, &phone.scan(qr.qr.expose(), SERVER))
        .await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
    tokio::time::sleep(Duration::from_secs(121)).await;
    assert_eq!(
        refused(&mut conn).await,
        Some(Refusal::Pairing(PairingRefusalReason::Expired))
    );
    assert_eq!(harness.status().await.pairing, Some(PairingView::Expired));
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_code_expires() {
    let mut harness = Harness::start().await;
    let (qr, _conn) = harness.begin().await;
    tokio::time::sleep(Duration::from_secs(121)).await;
    let status = harness
        .until(|status| status.pairing == Some(PairingView::Expired))
        .await;
    assert_eq!(status.link.state, cm_proto::RemoteLinkState::Idle);
    let _ = qr;
}

#[tokio::test(start_paused = true)]
async fn a_phone_speaking_no_common_version_is_refused() {
    let mut harness = Harness::start().await;
    let (qr, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    phone.versions = ProtocolVersions::new(&[7]).unwrap();
    conn.deliver(phone.device, &phone.scan(&qr, SERVER)).await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
    let error = harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::IncompatibleVersion);
    assert_eq!(
        refused(&mut conn).await,
        Some(Refusal::Pairing(PairingRefusalReason::UnsupportedVersion))
    );
    assert_eq!(harness.status().await.pairing, Some(PairingView::Refused));
}

#[tokio::test(start_paused = true)]
async fn a_pairing_the_keychain_refuses_is_declined_and_leaves_nothing() {
    let keychain = Arc::new(FlakyKeychain::default());
    let mut harness = Harness::with(Options {
        secrets: Arc::clone(&keychain) as Arc<dyn cm_platform::SecretStore>,
        ..Options::default()
    })
    .await;
    let (qr, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    conn.deliver(phone.device, &phone.scan(&qr, SERVER)).await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
    keychain.fail_writes(true);
    let error = harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::KeychainFailed);
    assert_eq!(
        refused(&mut conn).await,
        Some(Refusal::Pairing(PairingRefusalReason::Declined))
    );
    let rows = harness
        .store
        .call(|store| store.remote_phones())
        .await
        .unwrap();
    assert!(rows.is_empty());
    assert!(harness.status().await.phones.is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_sixth_phone_is_refused() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    for device in 1..=5 {
        let mut phone = FakePhone::new(device);
        harness.pair(&mut conn, &mut phone).await;
    }
    let error = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PhoneLimitReached);
    assert_eq!(error.params.get("limit").map(String::as_str), Some("5"));
    assert_eq!(harness.status().await.phone_limit, 5);
}

#[tokio::test(start_paused = true)]
async fn beginning_needs_the_switch_and_a_sign_in() {
    let harness = Harness::with(Options {
        is_enabled: false,
        ..Options::default()
    })
    .await;
    let error = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    harness
        .remote
        .set_enabled(true, testing::VERIFIED)
        .await
        .unwrap();
    harness
        .server
        .fail_next_code(cm_proto::ApiError::new(ErrorCode::RateLimited, "slow down"));
    let error = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::RateLimited);
    harness.server.sign_out();
    harness
        .until(|status| status.link.state == cm_proto::RemoteLinkState::Idle)
        .await;
    let error = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::AuthRequired);
    let error = harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::NotFound);
}

/// The phone that asked may give its request up; nobody else can end it that way, not even with
/// a withdrawal of their own or one sent from another device.
#[tokio::test(start_paused = true)]
async fn the_phone_that_asked_takes_its_request_back_and_nobody_else_can() {
    let mut harness = Harness::start().await;
    let (qr, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    conn.deliver(phone.device, &phone.scan(&qr, SERVER)).await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;

    let mut other = FakePhone::new(2);
    let _ = other.scan(&qr, SERVER);
    let theirs = other.withdraw();
    let ours = phone.withdraw();
    let mut forged = ours.clone();
    forged[5] ^= 1;
    for (from, payload) in [
        (other.device, &theirs),
        (phone.device, &theirs),
        (other.device, &ours),
        (phone.device, &forged),
    ] {
        conn.deliver(from, payload).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(
        matches!(
            harness.status().await.pairing,
            Some(PairingView::Requested { .. })
        ),
        "still asking"
    );

    conn.deliver(phone.device, &ours).await;
    let status = harness
        .until(|status| status.pairing == Some(PairingView::Withdrawn))
        .await;
    assert_eq!(
        status.link.state,
        cm_proto::RemoteLinkState::Idle,
        "nothing left to connect for"
    );
    assert_eq!(
        harness
            .remote
            .answer_pairing(testing::allow(), testing::APP)
            .await
            .unwrap_err()
            .code,
        ErrorCode::NotFound
    );
}
