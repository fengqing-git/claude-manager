#![allow(clippy::unwrap_used)]

use super::wire::{self, Frame};
use std::io;
use std::pin::Pin;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::task::{Context, Poll};
use tokio::io::{AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

/// A port that accepts at most `PORT_WRITE` bytes per write and records each write.
#[derive(Default)]
struct Port {
    writes: Arc<AtomicUsize>,
    bytes: Vec<u8>,
    keep: bool,
}

impl AsyncWrite for Port {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        let count = bytes.len().min(wire::PORT_WRITE);
        self.writes.fetch_add(1, Ordering::SeqCst);
        if self.keep {
            self.bytes.extend_from_slice(&bytes[..count]);
        }
        Poll::Ready(Ok(count))
    }
    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

fn data(id: u32, length: usize, fill: u8) -> Frame {
    Frame {
        kind: wire::DATA,
        id,
        data: vec![fill; length],
    }
}

fn credit(id: u32, count: u32) -> Frame {
    Frame {
        kind: wire::CREDIT,
        id,
        data: count.to_be_bytes().to_vec(),
    }
}

#[test]
fn the_largest_frame_encodes_to_one_port_write() {
    let mut bytes = Vec::new();
    wire::encode(&mut bytes, &data(1, wire::SEND_LIMIT, 7));
    assert_eq!(bytes.len(), wire::PORT_WRITE);
}

#[test]
fn the_encoding_is_the_unchanged_wire_format() {
    let mut bytes = Vec::new();
    wire::encode(&mut bytes, &credit(0x0102_0304, 0x0a0b_0c0d));
    let mut expected = b"CMB1".to_vec();
    expected.push(wire::CREDIT);
    expected.extend_from_slice(&[1, 2, 3, 4]);
    expected.extend_from_slice(&4u32.to_be_bytes());
    expected.extend_from_slice(&[0x0a, 0x0b, 0x0c, 0x0d]);
    assert_eq!(bytes, expected);
}

#[tokio::test]
async fn a_single_frame_is_one_write_and_readable() {
    let mut port = Port {
        keep: true,
        ..Port::default()
    };
    wire::write(&mut port, data(3, wire::SEND_LIMIT, 9))
        .await
        .unwrap();
    assert_eq!(port.writes.load(Ordering::SeqCst), 1);
    let frame = wire::read(&mut port.bytes.as_slice()).await.unwrap();
    assert_eq!((frame.kind, frame.id), (wire::DATA, 3));
    assert_eq!(frame.data, vec![9; wire::SEND_LIMIT]);
}

#[tokio::test]
async fn queued_frames_merge_and_parse_one_by_one() {
    let frames = vec![
        data(1, 100, 1),
        credit(1, 4096),
        data(3, 5000, 2),
        credit(3, 1),
        Frame::empty(wire::EOF, 3),
        data(1, wire::SEND_LIMIT, 3),
        credit(1, 9),
        data(5, 20_000, 4),
    ];
    let mut port = Port {
        keep: true,
        ..Port::default()
    };
    let mut queue = frames.iter().skip(1).map(|frame| Frame {
        kind: frame.kind,
        id: frame.id,
        data: frame.data.clone(),
    });
    let mut carry = None;
    let first = Frame {
        kind: frames[0].kind,
        id: frames[0].id,
        data: frames[0].data.clone(),
    };
    wire::write_batch(&mut port, first, &mut carry, || queue.next())
        .await
        .unwrap();
    // The 32 KiB frame cannot join the 5 small ones: it is carried to the next batch.
    let mut sent = port.writes.load(Ordering::SeqCst);
    assert_eq!(sent, 1);
    let carried = carry.take().unwrap();
    assert_eq!(carried.data.len(), wire::SEND_LIMIT);
    wire::write_batch(&mut port, carried, &mut carry, || queue.next())
        .await
        .unwrap();
    sent = port.writes.load(Ordering::SeqCst);
    assert_eq!(sent, 2);
    // The full-size frame fills its write, so the CREDIT behind it starts the third.
    let carried = carry.take().unwrap();
    assert_eq!(carried.kind, wire::CREDIT);
    wire::write_batch(&mut port, carried, &mut carry, || queue.next())
        .await
        .unwrap();
    assert_eq!(port.writes.load(Ordering::SeqCst), 3);
    assert!(carry.is_none());
    let mut reader = port.bytes.as_slice();
    for expected in &frames {
        let frame = wire::read(&mut reader).await.unwrap();
        assert_eq!(
            (frame.kind, frame.id, frame.data),
            (expected.kind, expected.id, expected.data.clone())
        );
    }
    assert!(reader.is_empty());
}

#[tokio::test]
async fn an_oversized_frame_is_still_refused() {
    let mut port = Port::default();
    let result = wire::write(&mut port, data(1, wire::LIMIT + 1, 0)).await;
    assert!(result.is_err());
}

/// The writer task as it was before the change.
async fn legacy_write(io: &mut (impl AsyncWrite + Unpin), frame: Frame) -> io::Result<()> {
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(b"CMB1");
    header.push(frame.kind);
    header.extend_from_slice(&frame.id.to_be_bytes());
    header.extend_from_slice(&(frame.data.len() as u32).to_be_bytes());
    io.write_all(&header).await?;
    io.write_all(&frame.data).await?;
    io.flush().await
}

async fn run(total: usize, payload: usize, batched: bool) -> (usize, std::time::Duration) {
    let (frames, mut outgoing) = mpsc::channel::<Frame>(64);
    let producer = tokio::spawn(async move {
        let mut sent = 0;
        let mut count = 0u32;
        while sent < total {
            let length = payload.min(total - sent);
            frames.send(data(1, length, 0xa5)).await.unwrap();
            sent += length;
            count += 1;
            if count.is_multiple_of(8) {
                frames.send(credit(1, 8 * 32 * 1024)).await.unwrap();
            }
        }
    });
    let mut port = Port::default();
    let writes = port.writes.clone();
    let started = std::time::Instant::now();
    let mut carry = None;
    loop {
        let first = match carry.take() {
            Some(frame) => Some(frame),
            None => outgoing.recv().await,
        };
        let Some(first) = first else { break };
        if batched {
            wire::write_batch(&mut port, first, &mut carry, || outgoing.try_recv().ok())
                .await
                .unwrap();
        } else {
            legacy_write(&mut port, first).await.unwrap();
        }
    }
    producer.await.unwrap();
    (writes.load(Ordering::SeqCst), started.elapsed())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "benchmark: cargo test --release -p cm-guest-bridge batch_tests::benchmark -- --ignored --nocapture"]
async fn benchmark() {
    let total = 256 * 1024 * 1024;
    for (name, payload, batched) in [
        ("before", wire::LIMIT, false),
        ("after", wire::SEND_LIMIT, true),
    ] {
        let mut runs = Vec::new();
        for _ in 0..3 {
            runs.push(run(total, payload, batched).await);
        }
        runs.sort_by_key(|run| run.1);
        let (writes, time) = runs[1];
        println!("{name}: {writes} port writes, {time:?} (median of 3)");
    }
}
