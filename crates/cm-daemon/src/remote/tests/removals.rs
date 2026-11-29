//! A phone that signed in to the member with this computer's QR code and never paired leaves the
//! member: refused, cancelled, timed out, given up, two requests at once, phone remote turned
//! off, a request already on its way, a pairing no session confirmed. One the member had
//! before, a paired one and a computer stay; a server that can't take it is asked again later,
//! after a restart too.

use std::sync::Arc;
use std::time::Duration;

use cm_platform::{MemoryStore, SecretStore};
use cm_proto::{ErrorCode, PairingView};
use cm_store::Store;

use crate::remote::testing::phone::FakePhone;
use crate::remote::testing::relay::RelayConn;
use crate::remote::testing::server::{COMPUTER, FakeServer, SERVER};
use crate::remote::testing::{self, Harness, Options};
use crate::store_handle::StoreHandle;

/// A member with this computer and nothing else, before the QR code is made.
async fn alone() -> Harness {
    let harness = Harness::start().await;
    harness.server.set_devices(vec![(COMPUTER, true)]);
    harness
}

/// `phone` signs in with the QR code, asks and reads the reply.
async fn asks(harness: &mut Harness, conn: &mut RelayConn, phone: &mut FakePhone, qr: &str) {
    harness.server.add_device(phone.device, "phone");
    conn.deliver(phone.device, &phone.scan(qr, SERVER)).await;
    Harness::reply(conn, phone).await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
}

async fn new_qr(harness: &Harness) -> String {
    harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap()
        .qr
        .expose()
        .to_owned()
}

async fn waiting(harness: &Harness) -> Vec<String> {
    harness
        .store
        .call(|store| store.remote_removals())
        .await
        .unwrap()
        .into_iter()
        .map(|record| record.device_id)
        .collect()
}

async fn signed_out_entries(harness: &Harness) -> usize {
    harness.status().await;
    harness
        .store
        .call(|store| store.remote_audit(&["unpairedSignedOut"], 50))
        .await
        .unwrap()
        .len()
}

#[tokio::test(start_paused = true)]
async fn a_phone_whose_pairing_failed_any_way_leaves_the_member() {
    for case in ["refuse", "cancel", "time out", "withdraw", "turn off"] {
        let mut harness = alone().await;
        let (qr, mut conn) = harness.begin().await;
        let mut phone = FakePhone::new(1);
        asks(&mut harness, &mut conn, &mut phone, &qr).await;
        match case {
            "refuse" => {
                harness
                    .remote
                    .answer_pairing(testing::refuse(), testing::APP)
                    .await
                    .unwrap();
            }
            "cancel" => harness.remote.cancel_pairing().await.unwrap(),
            "time out" => tokio::time::sleep(Duration::from_secs(121)).await,
            "withdraw" => conn.deliver(phone.device, &phone.withdraw()).await,
            _ => {
                harness.remote.set_enabled(false, None).await.unwrap();
            }
        }
        harness
            .until(|_| harness.server.removed() == [phone.device])
            .await;
        assert_eq!(signed_out_entries(&harness).await, 1, "{case}");
        assert!(waiting(&harness).await.is_empty(), "{case}");
        assert!(harness.status().await.notices.is_empty(), "{case}");
    }
}

/// Of two phones that asked with one QR code, the one that signed in with it leaves; one the
/// member had before, such as a phone paired with another computer, stays.
#[tokio::test(start_paused = true)]
async fn of_two_requests_only_the_new_phone_leaves() {
    let mut harness = Harness::start().await;
    let old = FakePhone::new(2);
    harness
        .server
        .set_devices(vec![(COMPUTER, true), (old.device, true)]);
    let (qr, mut conn) = harness.begin().await;
    let mut new = FakePhone::new(1);
    asks(&mut harness, &mut conn, &mut new, &qr).await;
    let mut old = old;
    conn.deliver(old.device, &old.scan(&qr, SERVER)).await;
    harness
        .until(|status| status.pairing == Some(PairingView::Conflict))
        .await;
    harness
        .until(|_| harness.server.removed() == [new.device])
        .await;
    tokio::time::sleep(Duration::from_secs(5 * 60)).await;
    assert_eq!(harness.server.removed(), [new.device]);
}

#[tokio::test(start_paused = true)]
async fn an_old_phone_a_paired_phone_and_a_computer_stay() {
    let mut harness = Harness::start().await;
    let mut old = FakePhone::new(2);
    let mut paired = FakePhone::new(3);
    harness
        .server
        .set_devices(vec![(COMPUTER, true), (old.device, true)]);
    let (_, mut conn) = harness.begin().await;
    // A paired phone, which also keeps the link up.
    let qr = new_qr(&harness).await;
    asks(&mut harness, &mut conn, &mut paired, &qr).await;
    harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap();
    let (_, sealed) = conn.next_data().await;
    paired.finish_pairing(&sealed);
    harness.connect(&mut conn, &mut paired).await;

    // One the member had before the QR code was made.
    let qr = new_qr(&harness).await;
    conn.deliver(old.device, &old.scan(&qr, SERVER)).await;
    Harness::reply(&mut conn, &mut old).await;
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
    harness
        .remote
        .answer_pairing(testing::refuse(), testing::APP)
        .await
        .unwrap();

    // A device the server lists as a computer is never removed, whatever asked.
    let qr = new_qr(&harness).await;
    let mut computer = FakePhone::new(4);
    conn.deliver(computer.device, &computer.scan(&qr, SERVER))
        .await;
    Harness::reply(&mut conn, &mut computer).await;
    harness.server.add_device(computer.device, "computer");
    harness
        .until(|status| matches!(status.pairing, Some(PairingView::Requested { .. })))
        .await;
    harness
        .remote
        .answer_pairing(testing::refuse(), testing::APP)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert!(harness.server.removed().is_empty());
    assert!(waiting(&harness).await.is_empty(), "nothing is tried again");
    assert_eq!(harness.status().await.phones.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_server_that_cannot_take_it_is_asked_again_later_even_after_a_restart() {
    let server = Arc::new(FakeServer::signed_in());
    let secrets: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
    let store = StoreHandle::new(Store::open_in_memory().unwrap());
    let options = || Options {
        server: Arc::clone(&server),
        secrets: Arc::clone(&secrets),
        store: store.clone(),
        ..Options::default()
    };
    let mut harness = Harness::with(options()).await;
    server.set_devices(vec![(COMPUTER, true)]);
    server.fail_removals();
    let (qr, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    asks(&mut harness, &mut conn, &mut phone, &qr).await;
    harness
        .remote
        .answer_pairing(testing::refuse(), testing::APP)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(90)).await;
    assert!(server.removed().is_empty());
    assert_eq!(waiting(&harness).await, [phone.device.to_string()]);
    let attempts = store.call(|store| store.remote_removals()).await.unwrap()[0].attempts;
    assert!(attempts >= 2, "tried {attempts} times");
    drop(harness);

    server.allow_removals();
    let harness = Harness::with(options()).await;
    harness.until(|_| server.removed() == [phone.device]).await;
    assert!(waiting(&harness).await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_request_on_its_way_when_the_pairing_ended_still_counts_for_a_while() {
    let mut harness = alone().await;
    let (_, mut conn) = harness.begin().await;
    // A paired phone keeps the link up once the pairing ended.
    let mut keeper = FakePhone::new(9);
    harness.server.add_device(keeper.device, "phone");
    harness.pair(&mut conn, &mut keeper).await;
    let qr = new_qr(&harness).await;
    harness.remote.cancel_pairing().await.unwrap();
    let mut late = FakePhone::new(1);
    harness.server.add_device(late.device, "phone");
    conn.deliver(late.device, &late.scan(&qr, SERVER)).await;
    harness
        .until(|_| harness.server.removed() == [late.device])
        .await;

    let qr = new_qr(&harness).await;
    harness.remote.cancel_pairing().await.unwrap();
    tokio::time::sleep(Duration::from_secs(121)).await;
    let mut later = FakePhone::new(2);
    harness.server.add_device(later.device, "phone");
    conn.deliver(later.device, &later.scan(&qr, SERVER)).await;
    tokio::time::sleep(Duration::from_secs(60)).await;
    assert_eq!(harness.server.removed(), [late.device], "too late to tell");
}

#[tokio::test(start_paused = true)]
async fn a_pairing_no_session_confirms_takes_its_new_phone_out_of_the_member() {
    let mut harness = alone().await;
    let (qr, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    asks(&mut harness, &mut conn, &mut phone, &qr).await;
    harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_secs(9 * 60)).await;
    assert_eq!(harness.status().await.phones.len(), 1);
    assert!(harness.server.removed().is_empty());
    tokio::time::sleep(Duration::from_secs(61)).await;
    harness.until(|status| status.phones.is_empty()).await;
    harness
        .until(|_| harness.server.removed() == [phone.device])
        .await;
}

#[tokio::test(start_paused = true)]
async fn no_qr_code_without_the_member_s_devices() {
    let harness = alone().await;
    harness.server.fail_listing(true);
    let codes = harness.server.codes();
    let error = harness
        .remote
        .begin_pairing(testing::APP)
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ServerUnreachable);
    assert_eq!(harness.server.codes(), codes, "no sign-in code was made");
    assert!(harness.status().await.pairing.is_none());
}
