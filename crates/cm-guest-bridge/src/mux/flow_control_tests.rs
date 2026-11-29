#![allow(clippy::unwrap_used)]

use super::{Endpoint, Role, Service, VERSION, wire};
use tokio::io::{AsyncReadExt, DuplexStream};

async fn peer() -> (
    Endpoint,
    DuplexStream,
    super::Incoming,
    tokio::sync::mpsc::Receiver<super::Incoming>,
) {
    let (transport, mut peer) = tokio::io::duplex(wire::WINDOW * 2);
    let (endpoint, mut incoming) = Endpoint::start(transport, Role::Guest, "flow-test").unwrap();
    let hello = wire::read(&mut peer).await.unwrap();
    assert_eq!(hello.kind, wire::HELLO);
    let mut data = VERSION.to_be_bytes().to_vec();
    data.push(1);
    data.extend_from_slice(b"flow-test");
    wire::write(
        &mut peer,
        wire::Frame {
            kind: wire::HELLO,
            id: 0,
            data,
        },
    )
    .await
    .unwrap();
    endpoint.ready().await.unwrap();
    wire::write(
        &mut peer,
        wire::Frame {
            kind: wire::OPEN,
            id: 1,
            data: vec![1],
        },
    )
    .await
    .unwrap();
    let accepted = wire::read(&mut peer).await.unwrap();
    assert_eq!((accepted.kind, accepted.id), (wire::ACCEPT, 1));
    let request = incoming.recv().await.unwrap();
    assert_eq!(request.service, Service::Ssh);
    (endpoint, peer, request, incoming)
}

#[tokio::test]
async fn fragmented_data_within_the_byte_window_survives_a_slow_consumer() {
    let (endpoint, mut peer, mut request, _incoming) = peer().await;
    let payload: Vec<u8> = (0..127 * 1024).map(|index| (index % 251) as u8).collect();
    for bytes in payload.chunks(1024) {
        wire::write(
            &mut peer,
            wire::Frame {
                kind: wire::DATA,
                id: 1,
                data: bytes.to_vec(),
            },
        )
        .await
        .unwrap();
    }
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    let mut received = vec![0; payload.len()];
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request.stream.read_exact(&mut received),
    )
    .await;
    endpoint.close();
    read.expect("legal buffered data must drain")
        .expect("fragmentation must not close the channel");
    assert_eq!(received, payload);
}

#[tokio::test]
async fn eof_drains_all_fragmented_bytes_before_closing() {
    let (endpoint, mut peer, mut request, _incoming) = peer().await;
    let payload = vec![42; 100_000];
    for bytes in payload.chunks(300) {
        wire::write(
            &mut peer,
            wire::Frame {
                kind: wire::DATA,
                id: 1,
                data: bytes.to_vec(),
            },
        )
        .await
        .unwrap();
    }
    wire::write(&mut peer, wire::Frame::empty(wire::EOF, 1))
        .await
        .unwrap();
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    let mut received = Vec::new();
    let read = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        request.stream.read_to_end(&mut received),
    )
    .await;
    endpoint.close();
    read.expect("EOF must finish after draining").unwrap();
    assert_eq!(received, payload);
}

#[tokio::test]
async fn a_slow_channel_does_not_block_other_management_channels() {
    let (endpoint, mut peer, _slow, mut incoming) = peer().await;
    for _ in 0..127 {
        wire::write(
            &mut peer,
            wire::Frame {
                kind: wire::DATA,
                id: 1,
                data: vec![7; 1024],
            },
        )
        .await
        .unwrap();
    }
    for _ in 0..16 {
        tokio::task::yield_now().await;
    }
    wire::write(
        &mut peer,
        wire::Frame {
            kind: wire::OPEN,
            id: 3,
            data: vec![1],
        },
    )
    .await
    .unwrap();
    let accepted = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        loop {
            let frame = wire::read(&mut peer).await.unwrap();
            if frame.kind == wire::ACCEPT && frame.id == 3 {
                break;
            }
            assert_eq!((frame.kind, frame.id), (wire::CREDIT, 1));
        }
    })
    .await;
    accepted.expect("another channel must stay responsive");
    let mut active = incoming.recv().await.unwrap();
    wire::write(
        &mut peer,
        wire::Frame {
            kind: wire::DATA,
            id: 3,
            data: b"active".to_vec(),
        },
    )
    .await
    .unwrap();
    let mut received = [0; 6];
    tokio::time::timeout(
        std::time::Duration::from_secs(2),
        active.stream.read_exact(&mut received),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(&received, b"active");
    endpoint.close();
}

#[tokio::test]
async fn a_peer_exceeding_the_byte_credit_is_still_rejected() {
    let (endpoint, mut peer, _slow, _incoming) = peer().await;
    let sent = tokio::time::timeout(std::time::Duration::from_secs(2), async {
        for _ in 0..(2 * wire::WINDOW / wire::LIMIT) {
            if wire::write(
                &mut peer,
                wire::Frame {
                    kind: wire::DATA,
                    id: 1,
                    data: vec![1; wire::LIMIT],
                },
            )
            .await
            .is_err()
            {
                break;
            }
        }
    })
    .await;
    sent.expect("invalid peer must not hang the transport");
    tokio::time::timeout(std::time::Duration::from_secs(2), endpoint.closed())
        .await
        .unwrap();
    assert_eq!(
        endpoint.inner.closed.borrow().as_deref(),
        Some("management receive window exceeded")
    );
    endpoint.close();
}
