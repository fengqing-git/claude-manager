#![allow(clippy::unwrap_used)]
use cm_guest_bridge::mux::{Endpoint, Role, Service};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn multiplexes_independent_streams_and_preserves_half_close() {
    let (a, b) = tokio::io::duplex(4096);
    let (host, _) = Endpoint::start(a, Role::Host, "instance-1").unwrap();
    let (guest, mut incoming) = Endpoint::start(b, Role::Guest, "instance-1").unwrap();
    let task = tokio::spawn(async move {
        guest.ready().await.unwrap();
        for _ in 0..2 {
            let mut request = incoming.recv().await.unwrap();
            tokio::spawn(async move {
                let mut bytes = Vec::new();
                request.stream.read_to_end(&mut bytes).await.unwrap();
                request.stream.write_all(&bytes).await.unwrap();
            });
        }
        guest.closed().await;
    });
    let (one, two) = tokio::join!(host.open(Service::Ssh), host.open(Service::Filesystem));
    for (mut stream, length) in [(one.unwrap(), 1_000_000), (two.unwrap(), 300_000)] {
        let writer = vec![42; length];
        stream.write_all(&writer).await.unwrap();
        stream.shutdown().await.unwrap();
        let mut bytes = Vec::new();
        stream.read_to_end(&mut bytes).await.unwrap();
        assert_eq!(bytes.len(), writer.len());
        assert!(bytes == writer);
    }
    drop(host);
    task.abort();
}
#[tokio::test]
async fn rejects_identity_mismatch_before_service_open() {
    let (a, b) = tokio::io::duplex(1024);
    let (host, _) = Endpoint::start(a, Role::Host, "one").unwrap();
    let (_guest, _) = Endpoint::start(b, Role::Guest, "two").unwrap();
    assert!(host.open(Service::Ssh).await.is_err());
}
