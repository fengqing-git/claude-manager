//! Nothing secret reaches the log or `Debug`: no QR text, sign-in code, token, key or phone
//! name.

use std::io::Write;
use std::sync::{Arc, Mutex, PoisonError};

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::remote::secrets::Pairings;
use crate::remote::testing::phone::{FakePhone, NAME};
use crate::remote::testing::server::{CODE, SERVER};
use crate::remote::testing::{self, Harness};

#[derive(Clone, Default)]
struct Captured(Arc<Mutex<Vec<u8>>>);

impl Write for Captured {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[tokio::test(start_paused = true)]
async fn the_log_and_debug_output_hold_no_secret() {
    let captured = Captured::default();
    let writer = captured.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::TRACE)
        .with_ansi(false)
        .with_writer(move || writer.clone())
        .finish();
    let _guard = tracing::subscriber::set_default(subscriber);

    let mut harness = Harness::start().await;
    let (qr, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    let request = phone.scan(&qr, SERVER);
    conn.deliver(phone.device, &request).await;
    Harness::reply(&mut conn, &mut phone).await;
    harness
        .until(|status| {
            matches!(
                status.pairing,
                Some(cm_proto::PairingView::Requested { .. })
            )
        })
        .await;
    let requested = harness.status().await;
    let view = harness
        .remote
        .answer_pairing(testing::allow(), testing::APP)
        .await
        .unwrap();
    let (_, answer) = conn.next_data().await;
    let grant = phone.finish_pairing(&answer);
    harness.connect(&mut conn, &mut phone).await;
    harness
        .call(
            &mut conn,
            &mut phone,
            "computer.get",
            r#"{"chat":{"protocol":1}}"#,
        )
        .await;
    let fresh = harness.remote.begin_pairing(testing::APP).await.unwrap();
    let id = harness.status().await.phones[0].id.clone();
    harness.remote.remove_phone(id, true).await.unwrap();
    conn.close(4002).await;
    let _conn = harness
        .relay
        .connected(crate::remote::testing::server::COMPUTER)
        .await;
    harness
        .until(|status| status.link.state == cm_proto::RemoteLinkState::Connected)
        .await;

    let pairings = Pairings::decode(&harness.secrets.pairings().unwrap().unwrap()).unwrap();
    let identity = URL_SAFE_NO_PAD.encode(pairings.identity.private_bytes());
    let push = URL_SAFE_NO_PAD.encode(grant.push_key.as_bytes());
    let debug = format!("{requested:?} {view:?} {fresh:?} {pairings:?} {grant:?}");
    let log = String::from_utf8(captured.0.lock().unwrap().clone()).unwrap();
    assert!(log.contains("a phone was paired"), "the log is captured");
    for secret in [
        qr.as_str(),
        fresh.qr.expose(),
        CODE,
        "secret-token",
        NAME,
        identity.as_str(),
        push.as_str(),
    ] {
        assert!(!log.contains(secret), "the log holds {secret}");
        assert!(!debug.contains(secret), "Debug holds {secret}");
    }
}
