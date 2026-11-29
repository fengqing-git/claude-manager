//! Keeping the computer awake, and the last word before it sleeps.

use std::time::Duration;

use tokio::sync::oneshot;

use crate::remote::awake::Turns;
use crate::remote::power::PowerSignal;
use crate::remote::testing::Harness;
use crate::remote::testing::phone::FakePhone;
use crate::remote::testing::relay::FromComputer;

struct Notice(Option<oneshot::Sender<()>>);

impl Drop for Notice {
    fn drop(&mut self) {
        if let Some(released) = self.0.take() {
            let _ = released.send(());
        }
    }
}

#[tokio::test(start_paused = true)]
async fn a_running_turn_keeps_the_computer_awake_and_a_minute_after() {
    let mut harness = Harness::start().await;
    harness.turns.send_replace(Turns {
        replying: 1,
        waiting_since: None,
    });
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(harness.power.held(), (false, 0), "no paired phone yet");

    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    harness.pair(&mut conn, &mut phone).await;
    harness.connect(&mut conn, &mut phone).await;
    let status = harness.until(|status| status.is_keeping_awake).await;
    assert!(status.is_keeping_awake);
    assert_eq!(harness.power.held(), (true, 1));

    harness.turns.send_replace(Turns::default());
    tokio::time::sleep(Duration::from_secs(59)).await;
    assert!(harness.status().await.is_keeping_awake);
    tokio::time::sleep(Duration::from_secs(2)).await;
    harness.until(|status| !status.is_keeping_awake).await;
    assert_eq!(harness.power.held(), (false, 1));

    // Stopped on a card: thirty minutes, then the minute's grace.
    harness.turns.send_replace(Turns {
        replying: 0,
        waiting_since: Some(tokio::time::Instant::now()),
    });
    harness.until(|status| status.is_keeping_awake).await;
    tokio::time::sleep(Duration::from_secs(29 * 60)).await;
    assert!(harness.status().await.is_keeping_awake);
    tokio::time::sleep(Duration::from_secs(60 + 61)).await;
    harness.until(|status| !status.is_keeping_awake).await;
}

#[tokio::test(start_paused = true)]
async fn a_phone_that_asked_lately_keeps_it_awake_until_off() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    harness.pair(&mut conn, &mut phone).await;
    harness.connect(&mut conn, &mut phone).await;
    assert!(!harness.status().await.is_keeping_awake);
    harness
        .call(
            &mut conn,
            &mut phone,
            "computer.get",
            r#"{"chat":{"protocol":1}}"#,
        )
        .await;
    harness.until(|status| status.is_keeping_awake).await;
    harness.remote.set_enabled(false, None).await.unwrap();
    assert!(!harness.status().await.is_keeping_awake);
    assert!(!harness.power.held().0);
}

#[tokio::test(start_paused = true)]
async fn before_sleep_the_relay_and_the_phones_hear_it() {
    let mut harness = Harness::start().await;
    let (_, mut conn) = harness.begin().await;
    let mut phone = FakePhone::new(1);
    harness.pair(&mut conn, &mut phone).await;
    harness.connect(&mut conn, &mut phone).await;
    let (released, was_released) = oneshot::channel();
    let started = tokio::time::Instant::now();
    assert!(
        harness
            .power
            .signal(PowerSignal::WillSleep(Box::new(Notice(Some(released)))))
            .await
    );
    assert_eq!(conn.next().await, FromComputer::Relay(vec![0x05, 0x01]));
    let FromComputer::Data { payload, .. } = conn.next().await else {
        panic!("the parting");
    };
    let Some(cm_remote::Received::Message(cm_remote::Message::Event(event))) =
        phone.receive(&payload)
    else {
        panic!("a parting event");
    };
    assert!(
        String::from_utf8(event.body.to_vec())
            .unwrap()
            .contains("asleep")
    );
    was_released.await.unwrap();
    assert!(tokio::time::Instant::now() - started < cm_platform::power::SLEEP_GRACE);
    harness.until(|status| !status.phones[0].is_connected).await;
}
