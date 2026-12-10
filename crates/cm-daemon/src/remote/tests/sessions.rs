//! Sessions with paired phones: who may open one, the version floor, rates, two phones at
//! once, keep-alive, the relay dropping frames, presence, removal and voiding.

use std::time::Duration;

use cm_proto::RemoteLinkState;
use cm_remote::{Message, Received, SessionRefusalReason};

use crate::remote::relay::frame::server;
use crate::remote::secrets::Pairings;
use crate::remote::testing::phone::{FakePhone, Refusal, refusal};
use crate::remote::testing::relay::{FromComputer, RelayConn};
use crate::remote::testing::server::{COMPUTER, USER};
use crate::remote::testing::{self, Harness, Options};

async fn paired_and_connected(harness: &mut Harness, device: u8) -> (RelayConn, FakePhone) {
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(device);
    harness.pair(&mut conn, &mut phone).await;
    harness.connect(&mut conn, &mut phone).await;
    (conn, phone)
}

async fn quiet(conn: &mut RelayConn, wait: Duration) -> bool {
    tokio::time::timeout(wait, conn.next()).await.is_err()
}

#[tokio::test(start_paused = true)]
async fn only_a_paired_phone_from_its_own_device_gets_a_session() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut paired = FakePhone::new(1);
    harness.pair(&mut conn, &mut paired).await;

    let mut stranger = FakePhone::new(2);
    let qr = harness.remote.begin_pairing(testing::APP).await.unwrap();
    stranger.scan(qr.qr.expose(), crate::remote::testing::server::SERVER);
    harness.remote.cancel_pairing().await.unwrap();
    conn.deliver(stranger.device, &stranger.open_session())
        .await;
    let (to, payload) = conn.next_data().await;
    assert_eq!(to, stranger.device);
    assert_eq!(
        refusal(&payload),
        Some(Refusal::Session(SessionRefusalReason::UnknownPhone))
    );

    // The paired phone's key from another device id is not that phone.
    conn.deliver(stranger.device, &paired.open_session()).await;
    let (_, payload) = conn.next_data().await;
    assert_eq!(
        refusal(&payload),
        Some(Refusal::Session(SessionRefusalReason::UnknownPhone))
    );
}

#[tokio::test(start_paused = true)]
async fn a_session_waits_fifteen_seconds_for_the_phones_hello() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    harness.pair(&mut conn, &mut phone).await;
    conn.deliver(phone.device, &phone.open_session()).await;
    let (_, answer) = conn.next_data().await;
    let hello = phone.session_answer(&answer);
    tokio::time::sleep(Duration::from_secs(16)).await;
    conn.deliver(phone.device, &hello).await;
    assert!(quiet(&mut conn, Duration::from_secs(2)).await);
    assert!(!harness.status().await.phones[0].is_connected);
}

#[tokio::test(start_paused = true)]
async fn a_session_below_the_version_the_phone_paired_with_is_dropped() {
    let secrets: std::sync::Arc<dyn cm_platform::SecretStore> =
        std::sync::Arc::new(cm_platform::MemoryStore::new());
    let store = crate::store_handle::StoreHandle::new(cm_store::Store::open_in_memory().unwrap());
    let mut phone = FakePhone::new(1);
    {
        let mut harness = Harness::with(Options {
            secrets: std::sync::Arc::clone(&secrets),
            store: store.clone(),
            ..Options::default()
        })
        .await;
        let (_, mut conn) = harness.begin().await;
        harness.pair(&mut conn, &mut phone).await;
    }
    let mut pairings = Pairings::decode(&secrets.pairings().unwrap().unwrap()).unwrap();
    for keys in pairings.phones.values_mut() {
        keys.protocol_floor = 2;
    }
    secrets.set_pairings(&pairings.encode().unwrap()).unwrap();

    let mut harness = Harness::with(Options {
        secrets,
        store,
        ..Options::default()
    })
    .await;
    let mut conn = harness.relay.connected(COMPUTER).await;
    conn.deliver(phone.device, &phone.open_session()).await;
    let (_, answer) = conn.next_data().await;
    let hello = phone.session_answer(&answer);
    conn.deliver(phone.device, &hello).await;
    assert!(quiet(&mut conn, Duration::from_secs(2)).await);
    assert!(!harness.status().await.phones[0].is_connected);
}

#[tokio::test(start_paused = true)]
async fn session_requests_are_limited_before_they_are_decrypted() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    harness.pair(&mut conn, &mut phone).await;
    // The pairing request counted too; the burst comes back in ten seconds.
    tokio::time::sleep(Duration::from_secs(10)).await;
    for _ in 0..8 {
        conn.deliver(phone.device, &phone.open_session()).await;
    }
    let mut answers = 0;
    while !quiet_or_count(&mut conn, &mut answers).await {}
    assert_eq!(answers, 5);
}

async fn quiet_or_count(conn: &mut RelayConn, answers: &mut usize) -> bool {
    match tokio::time::timeout(Duration::from_millis(500), conn.next()).await {
        Ok(FromComputer::Data { .. }) => {
            *answers += 1;
            false
        }
        Ok(_) => false,
        Err(_) => true,
    }
}

#[tokio::test(start_paused = true)]
async fn two_phones_are_served_at_once() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut first = FakePhone::new(1);
    let mut second = FakePhone::new(2);
    harness.pair(&mut conn, &mut first).await;
    harness.pair(&mut conn, &mut second).await;
    harness.connect(&mut conn, &mut first).await;
    harness.connect(&mut conn, &mut second).await;
    let status = harness
        .until(|status| status.phones.iter().all(|phone| phone.is_connected))
        .await;
    assert_eq!(status.phones.len(), 2);
    for phone in [&mut first, &mut second] {
        let response = harness
            .call(
                &mut conn,
                phone,
                "computer.get",
                r#"{"chat":{"protocol":1}}"#,
            )
            .await;
        assert!(response.result.is_ok());
    }
}

#[tokio::test(start_paused = true)]
async fn a_quiet_phone_is_pinged_and_dropped_when_it_stays_silent() {
    let mut harness = Harness::start().await;
    let (mut conn, mut phone) = paired_and_connected(&mut harness, 1).await;
    tokio::time::sleep(Duration::from_secs(31)).await;
    let (_, ping) = conn.next_data().await;
    assert!(phone.receive(&ping).is_none());
    assert_eq!(phone.outgoing().len(), 1, "a pong");
    tokio::time::sleep(Duration::from_secs(21)).await;
    harness.until(|status| !status.phones[0].is_connected).await;
}

#[tokio::test(start_paused = true)]
async fn a_frame_the_relay_dropped_ends_only_that_session() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut first = FakePhone::new(1);
    let mut second = FakePhone::new(2);
    harness.pair(&mut conn, &mut first).await;
    harness.pair(&mut conn, &mut second).await;
    harness.connect(&mut conn, &mut first).await;
    harness.connect(&mut conn, &mut second).await;
    let frame = first.request("computer.get", r#"{"chat":{"protocol":1}}"#);
    conn.deliver(first.device, &frame).await;
    let FromComputer::Data { to, sequence, .. } = conn.next().await else {
        panic!("a response");
    };
    assert_eq!(to, first.device);
    conn.send(server::undeliverable(first.device, sequence, 2))
        .await;
    let status = harness.until(|status| !status.phones[0].is_connected).await;
    assert!(status.phones[1].is_connected);
    assert_eq!(status.link.state, RemoteLinkState::Connected);

    conn.send(server::presence(&[(second.device, false)])).await;
    harness
        .until(|status| status.phones.iter().all(|phone| !phone.is_connected))
        .await;
}

#[tokio::test(start_paused = true)]
async fn presence_marks_paired_phones_online() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    harness.pair(&mut conn, &mut phone).await;
    conn.send(server::presence(&[
        (phone.device, true),
        (cm_remote::DeviceId::from_bytes([9; 16]), true),
    ]))
    .await;
    harness.until(|status| status.phones[0].is_online).await;
    conn.send(server::presence(&[(phone.device, false)])).await;
    harness.until(|status| !status.phones[0].is_online).await;
}

#[tokio::test(start_paused = true)]
async fn removing_a_connected_phone_tells_it_and_forgets_its_keys() {
    let mut harness = Harness::start().await;
    let (mut conn, mut phone) = paired_and_connected(&mut harness, 1).await;
    let id = harness.status().await.phones[0].id.clone();
    // A second phone keeps the socket open.
    harness.pair(&mut conn, &mut FakePhone::new(2)).await;
    let remote = harness.remote.clone();
    let removal = tokio::spawn(async move { remote.remove_phone(id, true).await });
    let (_, parting) = conn.next_data().await;
    let Some(Received::Message(Message::Event(event))) = phone.receive(&parting) else {
        panic!("a parting event");
    };
    let body = String::from_utf8(event.body.to_vec()).unwrap();
    assert!(body.contains("removed"), "{body}");
    assert!(removal.await.unwrap().unwrap());
    assert_eq!(harness.server.removed(), [phone.device]);
    assert_eq!(harness.status().await.phones.len(), 1);
    let pairings = Pairings::decode(&harness.secrets.pairings().unwrap().unwrap()).unwrap();
    assert!(pairings.phone_by_device(phone.device).is_none());
    assert_eq!(
        harness
            .store
            .call(|store| store.remote_phones())
            .await
            .unwrap()
            .len(),
        1
    );

    conn.deliver(phone.device, &phone.open_session()).await;
    let (_, payload) = conn.next_data().await;
    assert_eq!(
        refusal(&payload),
        Some(Refusal::Session(SessionRefusalReason::UnknownPhone))
    );
}

#[tokio::test(start_paused = true)]
async fn a_lost_phone_is_removed_here_even_when_the_server_fails() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    let id = harness.pair(&mut conn, &mut phone).await;
    harness.server.fail_removals();
    assert!(
        !harness
            .remote
            .remove_phone(id.to_string(), true)
            .await
            .unwrap()
    );
    assert!(harness.status().await.phones.is_empty());
    let error = harness
        .remote
        .remove_phone(id.to_string(), false)
        .await
        .unwrap_err();
    assert_eq!(error.code, cm_proto::ErrorCode::NotFound);
}

#[tokio::test(start_paused = true)]
async fn signing_out_voids_every_pairing() {
    let mut harness = Harness::start().await;
    let (mut conn, _phone) = paired_and_connected(&mut harness, 1).await;
    harness.server.sign_out();
    loop {
        if let FromComputer::Closed(_) = conn.next().await {
            break;
        }
    }
    let status = harness.until(|status| status.phones.is_empty()).await;
    assert_eq!(status.link.state, RemoteLinkState::Idle);
    assert!(harness.secrets.pairings().unwrap().is_none());
    assert!(
        harness
            .store
            .call(|store| store.remote_phones())
            .await
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(start_paused = true)]
async fn another_member_voids_the_pairings_too() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    harness.pair(&mut conn, &mut phone).await;
    harness.server.set_member(Some("someone-else"));
    harness.until(|status| status.phones.is_empty()).await;
    assert!(harness.secrets.pairings().unwrap().is_none());
    harness.server.set_member(Some(USER));
}

#[tokio::test(start_paused = true)]
async fn the_servers_device_list_removes_and_marks_phones() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut kept = FakePhone::new(1);
    let mut gone = FakePhone::new(2);
    harness.pair(&mut conn, &mut kept).await;
    harness.pair(&mut conn, &mut gone).await;
    harness.connect(&mut conn, &mut kept).await;
    harness.connect(&mut conn, &mut gone).await;
    harness
        .server
        .set_devices(vec![(COMPUTER, true), (kept.device, false)]);
    tokio::time::sleep(Duration::from_secs(601)).await;
    let status = harness.until(|status| status.phones.len() == 1).await;
    assert!(status.phones[0].is_signed_out);
}

#[tokio::test(start_paused = true)]
async fn a_pairing_no_session_confirms_is_dropped_after_ten_minutes() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    harness.pair(&mut conn, &mut phone).await;
    tokio::time::sleep(Duration::from_secs(9 * 60)).await;
    assert_eq!(harness.status().await.phones.len(), 1);
    tokio::time::sleep(Duration::from_secs(61)).await;
    harness.until(|status| status.phones.is_empty()).await;
}

#[tokio::test(start_paused = true)]
async fn new_switches_reach_a_connected_phone_at_once() {
    let mut harness = Harness::start().await;
    let (mut conn, mut phone) = paired_and_connected(&mut harness, 1).await;
    let id = harness.status().await.phones[0].id.clone();
    let updated = harness
        .remote
        .set_phone(cm_proto::UpdatePairedPhone {
            phone: id,
            name: Some(cm_proto::PhoneName::new("Work phone")),
            can_send: None,
            can_answer: None,
            can_use_full_access: Some(true),
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap();
    assert_eq!(updated.name.as_str(), "Work phone");
    assert!(updated.can_answer && updated.can_use_full_access);
    let (_, payload) = conn.next_data().await;
    let Some(Received::Message(Message::Event(event))) = phone.receive(&payload) else {
        panic!("a capabilities event");
    };
    let body = String::from_utf8(event.body.to_vec()).unwrap();
    assert!(body.contains("fullAccess"), "{body}");
    harness
        .remote
        .set_phone(cm_proto::UpdatePairedPhone {
            phone: updated.id.clone(),
            name: None,
            can_send: None,
            can_answer: Some(false),
            can_use_full_access: None,
            can_start_stop: None,
            can_use_terminal: None,
        })
        .await
        .unwrap();
    let (_, payload) = conn.next_data().await;
    let Some(Received::Message(Message::Event(event))) = phone.receive(&payload) else {
        panic!("a capabilities event");
    };
    let body = String::from_utf8(event.body.to_vec()).unwrap();
    assert!(
        !body.contains("fullAccess") && !body.contains("answer"),
        "full access goes with answering: {body}"
    );
}
