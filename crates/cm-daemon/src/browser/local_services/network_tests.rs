use std::net::Ipv4Addr;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_netstack::{NetConfig, NetStack};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;

use super::*;
use crate::browser::{broker, control};

struct Loopback;

#[async_trait::async_trait]
impl Connector for Loopback {
    async fn open(&self, destination: Endpoint) -> io::Result<Opened> {
        assert_eq!(destination.target, Target::Host);
        super::super::connect::open_host(destination.port).await
    }
}

fn host_access(service: &Arc<LocalServices>, instance: InstanceId) -> Access {
    Access::with_connector(Arc::clone(service), instance, Arc::new(Loopback))
}

async fn rpc(stream: &mut (impl AsyncRead + AsyncWrite + Unpin), request: Value) -> Value {
    tokio::time::timeout(std::time::Duration::from_secs(2), async {
        control::write(stream, &serde_json::to_vec(&request).unwrap())
            .await
            .unwrap();
        control::read(stream).await.unwrap()
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn actual_http_uses_the_fixed_host_loopback_through_the_private_broker() {
    tokio::time::timeout(std::time::Duration::from_secs(5), http_roundtrip())
        .await
        .unwrap();
}

async fn http_roundtrip() {
    let (service, first, second) = fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let destination = endpoint(Target::Host, port);
    permit(&service, first, destination, true).await;
    let peer = tokio::spawn(async move {
        let (mut stream, address) = listener.accept().await.unwrap();
        assert!(address.ip().is_loopback());
        let mut request = Vec::new();
        while !request.ends_with(b"\r\n\r\n") {
            request.push(stream.read_u8().await.unwrap());
            assert!(request.len() < 2048);
        }
        assert!(request.starts_with(b"GET /cm-owned-http HTTP/1.1\r\n"));
        stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 18\r\nConnection: close\r\n\r\ncm-http-fixture-42").await.unwrap();
    });
    let (mut client, endpoint) = tokio::io::duplex(32768);
    let (reader, writer) = tokio::io::split(endpoint);
    let stop = CancellationToken::new();
    let stack = Arc::new(NetStack::new(NetConfig::without_proxy()));
    let task = tokio::spawn(broker::serve_endpoint_with_local(
        first,
        reader,
        writer,
        stack,
        Some(host_access(&service, first)),
        broker::Vocabulary::Lan,
        stop.clone(),
    ));
    let allowed = rpc(
        &mut client,
        json!({"v":1,"id":1,"op":"local_check",
        "destination":{"target":"host","port":port},"source":{"kind":"browser_navigation"}}),
    )
    .await;
    assert_eq!(allowed["ok"], true);
    assert!(
        host_access(&service, second)
            .open(destination)
            .await
            .is_err()
    );
    let revision = lock(&service.state).revision(first);
    let connected = rpc(
        &mut client,
        json!({"v":1,"id":2,"op":"local_connect","policy_revision":revision,
        "connection":1,"target":"host","port":port}),
    )
    .await;
    assert_eq!(connected["ok"], true);
    let request = b"GET /cm-owned-http HTTP/1.1\r\nHost: host.cm.localhost\r\n\r\n";
    let written = rpc(
        &mut client,
        json!({"v":1,"id":3,"op":"write",
        "connection":1,"data":STANDARD.encode(request)}),
    )
    .await;
    assert_eq!(written["count"], request.len());
    let mut response = Vec::new();
    let mut id = 4;
    loop {
        let read = rpc(
            &mut client,
            json!({"v":1,"id":id,"op":"read",
            "connection":1,"limit":16384}),
        )
        .await;
        assert_eq!(read["ok"], true);
        let bytes = STANDARD.decode(read["data"].as_str().unwrap()).unwrap();
        if bytes.is_empty() {
            break;
        }
        response.extend(bytes);
        assert!(response.len() < 2048);
        id += 1;
    }
    assert!(response.ends_with(b"cm-http-fixture-42"));
    peer.await.unwrap();
    stop.cancel();
    assert!(task.await.unwrap().is_ok());
}

#[tokio::test]
async fn actual_websocket_is_closed_on_revoke_without_closing_another_account() {
    tokio::time::timeout(std::time::Duration::from_secs(5), websocket_roundtrip())
        .await
        .unwrap();
}

async fn websocket_roundtrip() {
    let (service, first, second) = fixture();
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
    let destination = endpoint(Target::Host, listener.local_addr().unwrap().port());
    permit(&service, first, destination, true).await;
    permit(&service, second, destination, true).await;
    let peer = tokio::spawn(async move {
        let mut clients = Vec::new();
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                request.push(stream.read_u8().await.unwrap());
                assert!(request.len() < 2048);
            }
            assert!(request.windows(18).any(|v| v == b"Upgrade: websocket"));
            stream.write_all(b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n\r\n").await.unwrap();
            clients.push(stream);
        }
        let mut closed = [0; 1];
        assert_eq!(clients[0].read(&mut closed).await.unwrap(), 0);
        let frame = [0x81, 0x83, 1, 2, 3, 4, b'o' ^ 1, b'w' ^ 2, b'n' ^ 3];
        let mut actual = [0; 9];
        clients[1].read_exact(&mut actual).await.unwrap();
        assert_eq!(actual, frame);
        clients[1].write_all(b"\x81\x03own").await.unwrap();
    });
    let a = host_access(&service, first);
    let b = host_access(&service, second);
    let handshake = b"GET /cm-owned-websocket HTTP/1.1\r\nHost: host.cm.localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n";
    let mut streams = Vec::new();
    for access in [&a, &b] {
        let mut stream = access.open(destination).await.unwrap();
        stream.write_all(handshake).await.unwrap();
        let mut response = Vec::new();
        while !response.ends_with(b"\r\n\r\n") {
            response.push(stream.read_u8().await.unwrap());
            assert!(response.len() < 2048);
        }
        assert!(response.starts_with(b"HTTP/1.1 101 "));
        assert!(
            response
                .windows(28)
                .any(|v| v == b"s3pPLMBiTxaQ9kYGzzhZRbK+xOo=")
        );
        streams.push(stream);
    }
    permit(&service, first, destination, false).await;
    let mut closed = [0; 1];
    assert_eq!(streams[0].read(&mut closed).await.unwrap(), 0);
    streams[1]
        .write_all(&[0x81, 0x83, 1, 2, 3, 4, b'o' ^ 1, b'w' ^ 2, b'n' ^ 3])
        .await
        .unwrap();
    let mut echoed = [0; 5];
    streams[1].read_exact(&mut echoed).await.unwrap();
    assert_eq!(&echoed, b"\x81\x03own");
    peer.await.unwrap();
    a.close().await.unwrap();
    b.close().await.unwrap();
}
