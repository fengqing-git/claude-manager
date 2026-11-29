//! What the settings point out about phones, why the link is down, a newly paired phone's
//! presence, and a refused phone hearing so before the link goes idle.

use std::time::Duration;

use cm_proto::{ErrorCode, PairingView, PhoneNoticeKind, RemoteLinkReason, RemoteLinkState};
use cm_remote::{DeviceId, PairingRefusalReason};

use crate::remote::relay::frame::server;
use crate::remote::testing::phone::{FakePhone, NAME, Refusal, refusal};
use crate::remote::testing::relay::{FromComputer, RelayConn};
use crate::remote::testing::server::{COMPUTER, SERVER};
use crate::remote::testing::{self, Harness, Options};

const PHONE: u8 = 2;

fn device(byte: u8) -> DeviceId {
    DeviceId::from_bytes([byte; 16])
}

async fn signs_in(conn: &mut RelayConn, device: DeviceId, name: &str) {
    conn.send(server::new_device(device, PHONE, name.as_bytes()))
        .await;
}

#[tokio::test(start_paused = true)]
async fn a_new_phone_is_noticed_unless_it_is_the_one_paired_here() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    // The phone that scans the code signs in first; another one does too meanwhile.
    signs_in(&mut conn, phone.device, NAME).await;
    signs_in(&mut conn, device(7), "Someone's Pixel").await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(harness.status().await.notices.is_empty());

    let id = harness.pair(&mut conn, &mut phone).await;
    let notices = harness
        .until(|status| !status.notices.is_empty())
        .await
        .notices;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].device, device(7).to_string());
    assert_eq!(notices[0].kind, PhoneNoticeKind::NewPhone);
    assert_eq!(
        notices[0].name.as_ref().map(cm_proto::PhoneName::as_str),
        Some("Someone's Pixel")
    );
    assert_eq!(notices[0].phone, None);

    // A phone paired here that signs in again is news, and says which it is.
    signs_in(&mut conn, phone.device, NAME).await;
    let notices = harness
        .until(|status| status.notices.len() == 2)
        .await
        .notices;
    assert_eq!(notices[0].device, phone.device.to_string());
    assert_eq!(notices[0].phone, Some(id.to_string()));
    signs_in(&mut conn, phone.device, NAME).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(harness.status().await.notices.len(), 2, "one per device");
}

#[tokio::test(start_paused = true)]
async fn only_phones_other_than_this_computer_are_noticed() {
    let mut harness = Harness::start().await;
    let (mut conn, _phone) = harness.paired().await;
    conn.send(server::new_device(device(7), 1, b"Studio")).await;
    conn.send(server::new_device(device(8), 9, b"Tablet")).await;
    signs_in(&mut conn, COMPUTER, "Studio").await;
    signs_in(&mut conn, device(9), "Pixel").await;
    let notices = harness
        .until(|status| !status.notices.is_empty())
        .await
        .notices;
    assert_eq!(notices.len(), 1, "{notices:?}");
    assert_eq!(notices[0].device, device(9).to_string());
}

#[tokio::test(start_paused = true)]
async fn a_noticed_phone_is_dismissed_or_signed_out() {
    let mut harness = Harness::start().await;
    let (mut conn, phone) = harness.paired().await;
    signs_in(&mut conn, device(7), "Pixel").await;
    harness.until(|status| status.notices.len() == 1).await;
    harness
        .remote
        .dismiss_notice(device(7).to_string())
        .await
        .unwrap();
    assert!(harness.status().await.notices.is_empty());
    let gone = harness
        .remote
        .dismiss_notice(device(7).to_string())
        .await
        .unwrap_err();
    assert_eq!(gone.code, ErrorCode::NotFound);

    signs_in(&mut conn, device(8), "Pixel").await;
    harness.until(|status| status.notices.len() == 1).await;
    harness.server.fail_removals();
    let failed = harness.remote.sign_out_phone(device(8).to_string()).await;
    assert!(!failed.unwrap());
    assert_eq!(harness.status().await.notices.len(), 1, "kept to try again");
    harness.server.allow_removals();
    assert!(
        harness
            .remote
            .sign_out_phone(device(8).to_string())
            .await
            .unwrap()
    );
    assert_eq!(harness.server.removed(), [device(8)]);
    assert!(harness.status().await.notices.is_empty());

    // Only what a notice names: never the paired phone, another device or this computer.
    for other in [phone.device.to_string(), device(9).to_string(), "x".into()] {
        let refused = harness.remote.sign_out_phone(other).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::NotFound);
    }
    assert_eq!(harness.server.removed(), [device(8)]);
}

#[tokio::test(start_paused = true)]
async fn signing_out_a_noticed_phone_paired_here_removes_it_first() {
    let mut harness = Harness::start().await;
    let (mut conn, phone) = harness.paired().await;
    // A second phone keeps the socket open.
    harness.pair(&mut conn, &mut FakePhone::new(3)).await;
    signs_in(&mut conn, phone.device, NAME).await;
    harness.until(|status| status.notices.len() == 1).await;
    assert!(
        harness
            .remote
            .sign_out_phone(phone.device.to_string())
            .await
            .unwrap()
    );
    let status = harness.status().await;
    assert_eq!(status.phones.len(), 1);
    assert!(status.notices.is_empty());
    assert_eq!(harness.server.removed(), [phone.device]);
}

#[tokio::test(start_paused = true)]
async fn a_lost_phone_the_server_did_not_sign_out_can_be_tried_again() {
    let mut harness = Harness::start().await;
    let (mut conn, phone) = harness.paired().await;
    harness.pair(&mut conn, &mut FakePhone::new(3)).await;
    let id = harness.status().await.phones[0].id.clone();
    harness.server.fail_removals();
    assert!(!harness.remote.remove_phone(id, true).await.unwrap());
    let status = harness.status().await;
    assert_eq!(status.phones.len(), 1);
    let [notice] = status.notices.as_slice() else {
        panic!("one notice: {:?}", status.notices);
    };
    assert_eq!(notice.kind, PhoneNoticeKind::SignOutFailed);
    assert_eq!(notice.device, phone.device.to_string());
    assert_eq!(
        notice.name.as_ref().map(cm_proto::PhoneName::as_str),
        Some(NAME)
    );
    assert_eq!(notice.phone, None);

    harness.server.allow_removals();
    let device = phone.device.to_string();
    assert!(harness.remote.sign_out_phone(device).await.unwrap());
    assert!(harness.status().await.notices.is_empty());
    assert_eq!(harness.server.removed(), [phone.device]);
}

#[tokio::test(start_paused = true)]
async fn signing_out_the_member_clears_the_notices() {
    let mut harness = Harness::start().await;
    let (mut conn, _phone) = harness.paired().await;
    signs_in(&mut conn, device(7), "Pixel").await;
    harness.until(|status| status.notices.len() == 1).await;
    harness.server.sign_out();
    let status = harness.until(|status| status.phones.is_empty()).await;
    assert!(status.notices.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_phone_paired_while_online_is_online_at_once() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    conn.send(server::presence(&[(phone.device, true)])).await;
    harness.pair(&mut conn, &mut phone).await;
    let status = harness.status().await;
    assert!(status.phones[0].is_online, "{:?}", status.phones);

    let mut offline = FakePhone::new(4);
    conn.send(server::presence(&[(offline.device, false)]))
        .await;
    harness.pair(&mut conn, &mut offline).await;
    assert!(!harness.status().await.phones[1].is_online);
}

#[tokio::test(start_paused = true)]
async fn idle_and_retrying_say_why() {
    let harness = Harness::with(Options {
        is_enabled: false,
        ..Options::default()
    })
    .await;
    assert_eq!(harness.status().await.link.reason, None);
    let on = harness
        .remote
        .set_enabled(true, testing::VERIFIED)
        .await
        .unwrap();
    assert_eq!(on.link.state, RemoteLinkState::Idle);
    assert_eq!(on.link.reason, Some(RemoteLinkReason::NoPhones));
    harness.server.sign_out();
    harness
        .until(|status| status.link.reason == Some(RemoteLinkReason::SignedOut))
        .await;
}

#[tokio::test(start_paused = true)]
async fn a_refused_phone_hears_it_before_the_link_goes_idle() {
    for cancel in [false, true] {
        let mut harness = Harness::start().await;
        let (qr, mut conn) = harness.begin().await;
        let mut phone = FakePhone::new(1);
        conn.deliver(phone.device, &phone.scan(&qr, SERVER)).await;
        Harness::reply(&mut conn, &mut phone).await;
        harness
            .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
            .await;
        if cancel {
            harness.remote.cancel_pairing().await.unwrap();
        } else {
            harness
                .remote
                .answer_pairing(testing::refuse(), testing::APP)
                .await
                .unwrap();
        }
        let (to, payload) = conn.next_data().await;
        assert_eq!(to, phone.device);
        assert_eq!(
            refusal(&payload),
            Some(Refusal::Pairing(PairingRefusalReason::Declined))
        );
        assert_eq!(conn.next().await, FromComputer::Closed(Some(1000)));
        let link = harness.status().await.link;
        assert_eq!(link.state, RemoteLinkState::Idle, "cancel: {cancel}");
        assert_eq!(link.reason, Some(RemoteLinkReason::NoPhones));
    }
}
