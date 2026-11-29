//! `instance.traffic` against an in-process daemon with the simulated runtime: a sample every
//! second while an account runs, one last sample at 0/0 when it stops, and none after.
//! Simulated accounts have no network, so every sample is zero; the rates themselves are
//! tested in `src/traffic.rs` and the counters in cm-netstack.
#![cfg(all(feature = "fake", unix))]
#![allow(clippy::unwrap_used)]

mod common;

use std::time::{Duration, Instant};

use cm_model::InstanceId;
use cm_proto::method;
use cm_proto::{Event, StartInstance, StopInstance, TrafficSample};
use common::{TestDaemon, next_event, ready_instance};

fn traffic_of(event: &Event, id: InstanceId) -> Option<TrafficSample> {
    match event {
        Event::InstanceTraffic(sample) if sample.instance == id => Some(*sample),
        _ => None,
    }
}

#[tokio::test]
async fn running_accounts_report_every_second_and_once_more_when_they_stop() {
    let daemon = TestDaemon::start().await;
    let client = daemon.client().await;
    let idle = ready_instance(&client, "Idle").await.instance.id;
    let work = ready_instance(&client, "Work").await.instance.id;
    let mut events = client.subscribe(None).await.unwrap();
    client
        .call::<method::InstanceStart>(StartInstance {
            instance: "Work".into(),
            wait: true,
        })
        .await
        .unwrap();

    let first = next_event(&mut events, |event| traffic_of(event, work).is_some()).await;
    let started = Instant::now();
    let second = next_event(&mut events, |event| {
        traffic_of(event, work).is_some() || traffic_of(event, idle).is_some()
    })
    .await;
    let between = started.elapsed();
    assert!(
        between > Duration::from_millis(300) && between < Duration::from_millis(2500),
        "{between:?}"
    );
    for event in [&first, &second] {
        let sample = traffic_of(event, work).expect("only the running account reports");
        assert_eq!(
            (sample.up, sample.down, sample.sent, sample.received),
            (0, 0, 0, 0)
        );
    }

    client
        .call::<method::InstanceStop>(StopInstance {
            instance: "Work".into(),
            force: false,
        })
        .await
        .unwrap();
    let stopped = Instant::now();
    let mut after = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(3), async {
        loop {
            let event = events.next_event().await.unwrap();
            if let Some(sample) = traffic_of(&event, work) {
                after.push((stopped.elapsed(), sample));
            }
            assert!(traffic_of(&event, idle).is_none());
        }
    })
    .await;
    // At most a sample from just before the stop, then the last one; then silence.
    assert!(!after.is_empty() && after.len() <= 2, "{after:?}");
    let (at, last) = after[after.len() - 1];
    assert!(at < Duration::from_millis(1500), "{after:?}");
    assert_eq!((last.up, last.down), (0, 0));
    daemon.stop().await;
}
