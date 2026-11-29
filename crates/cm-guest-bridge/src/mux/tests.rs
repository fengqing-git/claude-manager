#![allow(clippy::unwrap_used)]

use super::*;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::{Context, Poll};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream, ReadBuf};

struct ClosedGuestPort {
    stream: DuplexStream,
    opened: Arc<AtomicBool>,
    discarded: Arc<AtomicUsize>,
}

impl AsyncRead for ClosedGuestPort {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buffer: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_read(context, buffer)
    }
}

impl AsyncWrite for ClosedGuestPort {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bytes: &[u8],
    ) -> Poll<io::Result<usize>> {
        if !self.opened.load(Ordering::SeqCst) {
            self.discarded.fetch_add(bytes.len(), Ordering::SeqCst);
            return Poll::Ready(Ok(bytes.len()));
        }
        Pin::new(&mut self.stream).poll_write(context, bytes)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.stream).poll_shutdown(context)
    }
}

fn delayed_port() -> (
    ClosedGuestPort,
    DuplexStream,
    Arc<AtomicBool>,
    Arc<AtomicUsize>,
) {
    let (host, guest) = tokio::io::duplex(4096);
    let opened = Arc::new(AtomicBool::new(false));
    let discarded = Arc::new(AtomicUsize::new(0));
    (
        ClosedGuestPort {
            stream: host,
            opened: opened.clone(),
            discarded: discarded.clone(),
        },
        guest,
        opened,
        discarded,
    )
}

async fn let_tasks_run() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

#[tokio::test(start_paused = true)]
async fn send_first_cannot_open_a_service_if_the_early_hello_is_discarded() {
    let (io, guest_io, opened, discarded) = delayed_port();
    let (host, _) =
        Endpoint::start_with_hello_order(io, Role::Host, "instance-1", HostHelloOrder::SendFirst)
            .unwrap();
    let_tasks_run().await;
    assert!(discarded.load(Ordering::SeqCst) > 0);

    opened.store(true, Ordering::SeqCst);
    let (guest, mut incoming) = Endpoint::start(guest_io, Role::Guest, "instance-1").unwrap();
    host.ready().await.unwrap();
    let error = host.open(Service::Filesystem).await.err().unwrap();
    assert_eq!(error.kind(), io::ErrorKind::BrokenPipe);
    assert!(incoming.try_recv().is_err());
    assert!(!*guest.inner.ready.borrow());
    host.close();
    guest.close();
}

#[tokio::test(start_paused = true)]
async fn verified_peer_first_survives_a_port_that_discards_early_writes() {
    let (io, guest_io, opened, discarded) = delayed_port();
    let (host, _) =
        Endpoint::start_with_hello_order(io, Role::Host, "instance-1", HostHelloOrder::AfterPeer)
            .unwrap();
    let_tasks_run().await;
    assert_eq!(discarded.load(Ordering::SeqCst), 0);

    opened.store(true, Ordering::SeqCst);
    let (guest, mut incoming) = Endpoint::start(guest_io, Role::Guest, "instance-1").unwrap();
    tokio::time::timeout(Duration::from_secs(1), guest.ready())
        .await
        .unwrap()
        .unwrap();
    let (stream, request) = tokio::join!(host.open(Service::Filesystem), incoming.recv());
    let mut stream = stream.unwrap();
    let mut request = request.unwrap();
    assert_eq!(request.service, Service::Filesystem);
    assert_eq!(discarded.load(Ordering::SeqCst), 0);
    stream.write_all(b"request").await.unwrap();
    let mut payload = [0; 7];
    request.stream.read_exact(&mut payload).await.unwrap();
    assert_eq!(&payload, b"request");
    request.stream.write_all(b"response").await.unwrap();
    let mut response = [0; 8];
    stream.read_exact(&mut response).await.unwrap();
    assert_eq!(&response, b"response");
    host.close();
    guest.close();
}

#[tokio::test(start_paused = true)]
async fn a_verified_peer_first_host_never_answers_an_invalid_hello() {
    for (version, role, identity) in [
        (VERSION, 2, "another-instance"),
        (VERSION + 1, 2, "instance-1"),
        (VERSION, 1, "instance-1"),
    ] {
        let (host_io, mut guest_io) = tokio::io::duplex(4096);
        let (host, _) = Endpoint::start_with_hello_order(
            host_io,
            Role::Host,
            "instance-1",
            HostHelloOrder::AfterPeer,
        )
        .unwrap();
        let mut data = version.to_be_bytes().to_vec();
        data.push(role);
        data.extend_from_slice(identity.as_bytes());
        wire::write(
            &mut guest_io,
            wire::Frame {
                kind: wire::HELLO,
                id: 0,
                data,
            },
        )
        .await
        .unwrap();
        assert!(host.ready().await.is_err());
        let mut response = Vec::new();
        tokio::time::timeout(Duration::from_secs(1), guest_io.read_to_end(&mut response))
            .await
            .unwrap()
            .unwrap();
        assert!(response.is_empty());
        host.close();
    }
}

#[tokio::test(start_paused = true)]
async fn cancelling_a_peer_first_handshake_releases_the_transport() {
    let (host_io, mut guest_io) = tokio::io::duplex(4096);
    let (host, _) = Endpoint::start_with_hello_order(
        host_io,
        Role::Host,
        "instance-1",
        HostHelloOrder::AfterPeer,
    )
    .unwrap();
    let_tasks_run().await;
    host.close();
    let mut response = Vec::new();
    tokio::time::timeout(Duration::from_secs(1), guest_io.read_to_end(&mut response))
        .await
        .unwrap()
        .unwrap();
    assert!(response.is_empty());
    assert!(host.ready().await.is_err());
}
