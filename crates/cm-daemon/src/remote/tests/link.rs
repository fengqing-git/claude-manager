//! The relay link: its states, back-off under a paused clock, and what each close or refusal
//! leads to.

use std::sync::Arc;
use std::time::Duration;

use cm_proto::{RemoteLinkReason, RemoteLinkState};
use tokio::time::Instant;

use crate::remote::relay::frame::server;
use crate::remote::testing::relay::{Answer, FromComputer};
use crate::remote::testing::secrets::FlakyKeychain;
use crate::remote::testing::server::COMPUTER;
use crate::remote::testing::{self, Harness, Options};

fn refuse(status: u16, code: &'static str, retry_after: Option<u64>) -> Answer {
    Answer::Refuse {
        status,
        code,
        retry_after,
    }
}

async fn state(harness: &Harness) -> RemoteLinkState {
    harness.status().await.link.state
}

#[tokio::test(start_paused = true)]
async fn the_link_follows_the_switch_and_whether_there_is_anything_to_connect_for() {
    let mut harness = Harness::with(Options {
        is_enabled: false,
        ..Options::default()
    })
    .await;
    assert_eq!(state(&harness).await, RemoteLinkState::Off);
    harness
        .remote
        .set_enabled(true, testing::VERIFIED)
        .await
        .unwrap();
    assert_eq!(state(&harness).await, RemoteLinkState::Idle);
    assert!(!harness.relay.dials_within(Duration::from_secs(60)).await);

    let (_, mut conn) = harness.begin().await;
    harness.remote.cancel_pairing().await.unwrap();
    assert_eq!(conn.next().await, FromComputer::Closed(Some(1000)));
    assert_eq!(state(&harness).await, RemoteLinkState::Idle);

    let (_, mut conn) = harness.begin().await;
    let status = harness.remote.set_enabled(false, None).await.unwrap();
    assert_eq!(status.link.state, RemoteLinkState::Off);
    assert!(status.pairing.is_none());
    assert_eq!(conn.next().await, FromComputer::Relay(vec![0x05, 0x02]));
    assert_eq!(conn.next().await, FromComputer::Closed(Some(1000)));
}

#[tokio::test(start_paused = true)]
async fn retries_with_exponential_backoff_and_resets_after_a_wake() {
    let mut harness = Harness::start().await;
    for _ in 0..3 {
        harness.relay.answer_next(refuse(500, "internal", None));
    }
    harness.remote.begin_pairing(testing::APP).await.unwrap();
    let mut dialled = Vec::new();
    for _ in 0..3 {
        assert!(harness.relay.accept().await.is_none());
        dialled.push(Instant::now());
    }
    let status = harness.until(|status| status.link.retry_at.is_some()).await;
    assert_eq!(status.link.state, RemoteLinkState::Retrying);
    let conn = harness.relay.connected(COMPUTER).await;
    let fourth = Instant::now();
    let waits: Vec<u64> = dialled
        .windows(2)
        .map(|pair| (pair[1] - pair[0]).as_secs())
        .chain([(fourth - dialled[2]).as_secs()])
        .collect();
    assert_eq!(waits, [1, 2, 4]);
    harness
        .until(|status| status.link.state == RemoteLinkState::Connected)
        .await;

    // Losing it at once backs off further; a wake tries at once.
    drop(conn);
    harness
        .until(|status| status.link.state == RemoteLinkState::Retrying)
        .await;
    harness
        .power
        .signal(crate::remote::power::PowerSignal::Woke)
        .await;
    let woke = Instant::now();
    let _conn = harness.relay.connected(COMPUTER).await;
    assert!(Instant::now() - woke < Duration::from_millis(100));
}

#[tokio::test(start_paused = true)]
async fn a_replaced_socket_waits_for_reconnect() {
    let mut harness = Harness::start().await;
    let (mut conn, _phone) = harness.paired().await;
    conn.close(4001).await;
    harness
        .until(|status| status.link.state == RemoteLinkState::Replaced)
        .await;
    assert!(!harness.relay.dials_within(Duration::from_secs(120)).await);
    harness.remote.reconnect().await.unwrap();
    let _conn = harness.relay.connected(COMPUTER).await;
    harness
        .until(|status| status.link.state == RemoteLinkState::Connected)
        .await;
}

/// An older server closes with 4003 when its subscription check fails; this app has no
/// subscription, so it waits a while and connects again by itself.
#[tokio::test(start_paused = true)]
async fn an_older_servers_subscription_refusal_is_tried_again_later() {
    let mut harness = Harness::start().await;
    let (mut conn, _phone) = harness.paired().await;
    conn.close(4003).await;
    let link = harness
        .until(|status| status.link.state == RemoteLinkState::Retrying)
        .await
        .link;
    assert_eq!(link.reason, Some(RemoteLinkReason::Rejected));
    assert!(link.retry_at.is_some());
    assert!(!harness.relay.dials_within(Duration::from_secs(120)).await);
    let _conn = harness.relay.connected(COMPUTER).await;
    harness
        .until(|status| status.link.state == RemoteLinkState::Connected)
        .await;
}

#[tokio::test(start_paused = true)]
async fn a_signed_out_socket_renews_the_token_first() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    conn.close(4002).await;
    let _conn = harness.relay.connected(COMPUTER).await;
    assert_eq!(harness.server.renewed(), ["secret-token-1"]);
    let upgrades = harness.relay.upgrades();
    assert_eq!(
        upgrades[1].authorization.as_deref(),
        Some("Bearer secret-token-2")
    );
}

#[tokio::test(start_paused = true)]
async fn an_unauthorized_upgrade_is_tried_once_more_with_a_renewed_token() {
    let mut harness = Harness::start().await;
    harness.relay.answer_next(refuse(401, "unauthorized", None));
    harness.remote.begin_pairing(testing::APP).await.unwrap();
    assert!(harness.relay.accept().await.is_none());
    let started = Instant::now();
    let _conn = harness.relay.connected(COMPUTER).await;
    assert!(Instant::now() - started < Duration::from_millis(100));
    let upgrades = harness.relay.upgrades();
    assert_eq!(
        upgrades[0].authorization.as_deref(),
        Some("Bearer secret-token-1")
    );
    assert_eq!(
        upgrades[1].authorization.as_deref(),
        Some("Bearer secret-token-2")
    );
    assert_eq!(upgrades[1].protocol.as_deref(), Some("cm-relay.1"));
    assert_eq!(
        upgrades[1].device.as_deref(),
        Some(COMPUTER.to_string().as_str())
    );
    assert_eq!(upgrades[1].app_version.as_deref(), Some(cm_proto::VERSION));
    assert!(upgrades[1].platform.is_some());
}

#[tokio::test(start_paused = true)]
async fn the_server_says_how_long_to_wait() {
    use cm_proto::RemoteLinkReason::{DeviceLimit, Rejected, ServerBusy};
    for (answer, wait, reason) in [
        (
            refuse(429, "rate_limited", Some(42)),
            Duration::from_secs(42),
            ServerBusy,
        ),
        (
            refuse(503, "relay_unavailable", Some(30)),
            Duration::from_secs(30),
            ServerBusy,
        ),
        (
            refuse(403, "relay_limit_reached", None),
            Duration::from_secs(300),
            DeviceLimit,
        ),
        (
            refuse(400, "invalid_request", None),
            Duration::from_secs(300),
            Rejected,
        ),
    ] {
        let mut harness = Harness::start().await;
        let (mut conn, _phone) = harness.paired().await;
        harness.relay.answer_next(answer);
        // The relay asks to come back at once, and then refuses.
        conn.close(4005).await;
        assert!(harness.relay.accept().await.is_none());
        let refused = Instant::now();
        let link = harness
            .until(|status| status.link.reason == Some(reason))
            .await
            .link;
        assert_eq!(link.state, RemoteLinkState::Retrying);
        assert!(link.retry_at.is_some());
        let _conn = harness.relay.connected(COMPUTER).await;
        let waited = Instant::now() - refused;
        assert!(
            waited >= wait && waited < wait + Duration::from_secs(1),
            "{waited:?}"
        );
    }
}

/// As while the server restarts: the next tries come shortly, however often it happens.
#[tokio::test(start_paused = true)]
async fn a_handshake_cut_short_is_tried_again_shortly() {
    let mut harness = Harness::start().await;
    let (conn, _phone) = harness.paired().await;
    for answered in [
        b"".as_slice(),
        b"HTTP/1.1 101 Swi",
        b"\x15\x03\x03\x00\x02\x02\x50\r\n\r\n",
        b"HTTP/1.1 101 Switching Protocols\r\n\r\n",
        b"HTTP/1.1 503 Service Unavailable\r\n\r\n",
    ] {
        harness.relay.answer_next(Answer::Cut(answered));
    }
    drop(conn);
    let mut before = Instant::now();
    for _ in 0..5 {
        assert!(harness.relay.accept().await.is_none());
        let waited = before.elapsed();
        assert!(waited <= Duration::from_secs(31), "{waited:?}");
        before = Instant::now();
        let link = harness
            .until(|status| status.link.state == RemoteLinkState::Retrying)
            .await
            .link;
        assert_eq!(link.reason, Some(RemoteLinkReason::Unreachable));
    }
    let _conn = harness.relay.connected(COMPUTER).await;
    let waited = before.elapsed();
    assert!(waited <= Duration::from_secs(31), "{waited:?}");
    harness
        .until(|status| status.link.state == RemoteLinkState::Connected)
        .await;
}

#[tokio::test(start_paused = true)]
async fn close_codes_set_the_next_attempt() {
    for (code, least, most) in [(1012, 1, 6), (1009, 300, 301), (4005, 0, 1)] {
        let mut harness = Harness::start().await;
        let (mut conn, _phone) = harness.paired().await;
        conn.close(code).await;
        let closed = Instant::now();
        let _conn = harness.relay.connected(COMPUTER).await;
        let waited = (Instant::now() - closed).as_secs();
        assert!((least..most).contains(&waited), "{code}: {waited}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_socket_without_a_hello_is_given_up() {
    let mut harness = Harness::start().await;
    harness.remote.begin_pairing(testing::APP).await.unwrap();
    let mut conn = harness.relay.accept().await.unwrap();
    assert_eq!(conn.next().await, FromComputer::Closed(Some(1000)));
    let _conn = harness.relay.connected(COMPUTER).await;
}

#[tokio::test(start_paused = true)]
async fn an_unreadable_keychain_pauses_until_reconnect() {
    let keychain = Arc::new(FlakyKeychain::default());
    keychain.fail_reads(true);
    let harness = Harness::with(Options {
        secrets: Arc::clone(&keychain) as Arc<dyn cm_platform::SecretStore>,
        ..Options::default()
    })
    .await;
    assert_eq!(state(&harness).await, RemoteLinkState::KeychainFailed);
    let refused = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(refused.code, cm_proto::ErrorCode::KeychainFailed);
    keychain.fail_reads(false);
    harness.remote.reconnect().await.unwrap();
    assert_eq!(state(&harness).await, RemoteLinkState::Idle);
}

#[tokio::test(start_paused = true)]
async fn frames_of_unknown_types_are_skipped_and_new_phones_noted() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    conn.send(vec![0x09, 1, 2, 3]).await;
    conn.send(vec![0x05, 0xc0]).await;
    conn.send(server::new_device(
        cm_remote::DeviceId::from_bytes([7; 16]),
        2,
        "Zoe\n的\u{202E} Pixel".as_bytes(),
    ))
    .await;
    conn.send(server::new_device(
        cm_remote::DeviceId::from_bytes([8; 16]),
        2,
        b"\x01\x02",
    ))
    .await;
    // This computer's own QR code is showing: the notices wait for the pairing to end.
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(harness.status().await.notices.is_empty());
    assert_eq!(state(&harness).await, RemoteLinkState::Connected);
    harness.remote.cancel_pairing().await.unwrap();
    let notices = harness
        .until(|status| status.notices.len() == 2)
        .await
        .notices;
    assert_eq!(notices[0].name, None);
    assert_eq!(
        notices[1].name.as_ref().map(cm_proto::PhoneName::as_str),
        Some("Zoe 的 Pixel")
    );
    assert_eq!(
        notices[1].device,
        cm_remote::DeviceId::from_bytes([7; 16]).to_string()
    );
    assert_eq!(notices[1].kind, cm_proto::PhoneNoticeKind::NewPhone);
    assert_eq!(notices[1].phone, None);
}

#[tokio::test(start_paused = true)]
async fn the_preference_switches_it_off_too() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    harness
        .preferences
        .send_modify(|preferences| preferences.phone_remote = false);
    assert_eq!(conn.next().await, FromComputer::Relay(vec![0x05, 0x02]));
    assert_eq!(conn.next().await, FromComputer::Closed(Some(1000)));
    harness
        .until(|status| status.link.state == RemoteLinkState::Off)
        .await;
}
