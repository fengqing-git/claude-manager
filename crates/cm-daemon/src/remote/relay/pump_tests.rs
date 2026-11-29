use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio_tungstenite::tungstenite::protocol::Role;

use super::*;

async fn pumped() -> (SocketHandle, WebSocketStream<tokio::io::DuplexStream>) {
    let (near, far) = tokio::io::duplex(1 << 16);
    let computer = WebSocketStream::from_raw_socket(near, Role::Client, None).await;
    let relay = WebSocketStream::from_raw_socket(far, Role::Server, None).await;
    (spawn(computer, Heartbeat::RELAY), relay)
}

#[tokio::test(start_paused = true)]
async fn frames_pass_both_ways_and_flushes_are_answered() {
    let (mut handle, mut relay) = pumped().await;
    handle
        .outgoing
        .try_send(Outgoing::Frame(vec![1, 2, 3]))
        .unwrap();
    handle.outgoing.try_send(Outgoing::Flush(7)).unwrap();
    assert_eq!(
        relay.next().await.unwrap().unwrap(),
        Message::Binary(vec![1, 2, 3].into())
    );
    assert_eq!(handle.incoming.recv().await, Some(SocketEvent::Flushed(7)));
    relay.send(Message::Binary(vec![9].into())).await.unwrap();
    assert_eq!(
        handle.incoming.recv().await,
        Some(SocketEvent::Frame(vec![9]))
    );
    handle.outgoing.try_send(Outgoing::Close(1001)).unwrap();
    let Some(Ok(Message::Close(Some(frame)))) = relay.next().await else {
        panic!("a close");
    };
    assert_eq!(u16::from(frame.code), 1001);
}

#[tokio::test(start_paused = true)]
async fn pings_every_25_seconds_and_gives_up_10_seconds_after_an_unanswered_one() {
    let (mut handle, relay) = pumped().await;
    let started = tokio::time::Instant::now();
    // Nobody reads on the relay's side, so no pong comes back.
    let event = handle.incoming.recv().await;
    assert_eq!(
        event,
        Some(SocketEvent::Closed {
            code: None,
            why: "no pong"
        })
    );
    assert_eq!(started.elapsed(), Duration::from_secs(35));
    drop(relay);
}

#[tokio::test(start_paused = true)]
async fn an_answered_ping_keeps_the_socket() {
    let (mut handle, mut relay) = pumped().await;
    let pings = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counted = std::sync::Arc::clone(&pings);
    let reading = tokio::spawn(async move {
        while let Some(Ok(message)) = relay.next().await {
            if matches!(message, Message::Ping(_)) {
                counted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        }
    });
    let waited = tokio::time::timeout(Duration::from_secs(90), handle.incoming.recv()).await;
    assert!(waited.is_err(), "the socket stayed: {waited:?}");
    assert_eq!(pings.load(std::sync::atomic::Ordering::SeqCst), 3);
    reading.abort();
}

#[tokio::test(start_paused = true)]
async fn a_close_from_the_relay_reports_its_code() {
    let (mut handle, mut relay) = pumped().await;
    relay
        .send(Message::Close(Some(CloseFrame {
            code: CloseCode::from(4001),
            reason: "replaced".into(),
        })))
        .await
        .unwrap();
    assert_eq!(
        handle.incoming.recv().await,
        Some(SocketEvent::Closed {
            code: Some(4001),
            why: "closed"
        })
    );
}
