#![allow(clippy::unwrap_used)]

use std::net::{Ipv4Addr, SocketAddrV4};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cm_netstack::NetConfig;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt, DuplexStream};

use super::*;
use crate::browser::broker::test_proxy::Proxy;

const REMOTE: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(93, 184, 216, 34), 443);

async fn send(stream: &mut DuplexStream, value: Value) {
    let body = serde_json::to_vec(&value).unwrap();
    stream.write_u32(body.len() as u32).await.unwrap();
    stream.write_all(&body).await.unwrap();
}

async fn receive(stream: &mut DuplexStream) -> Value {
    let frame = tokio::time::timeout(Duration::from_secs(3), wire::read_frame(stream))
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    serde_json::from_slice(&frame).unwrap()
}

async fn connect(stream: &mut DuplexStream) {
    send(
        stream,
        json!({"v":1,"op":"connect","id":1,"connection":1,"ip":REMOTE.ip(),"port":REMOTE.port()}),
    )
    .await;
    assert_eq!(receive(stream).await, json!({"v":1,"id":1,"ok":true}));
}

#[tokio::test]
async fn forwards_opaque_bytes_and_eof_drains_only_its_own_channel() {
    let proxy = Proxy::start().await;
    let stack = Arc::new(NetStack::new(NetConfig::new(proxy.config())));
    let outside = stack.native();
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let (reader, writer) = tokio::io::split(server);
    let account = InstanceId::generate();
    let task = tokio::spawn(serve_endpoint(
        account,
        reader,
        writer,
        Arc::clone(&stack),
        super::Vocabulary::Lan,
        CancellationToken::new(),
    ));
    connect(&mut client).await;
    let bytes = b"\x16\x03\x03\x00\x06test\x00\xff";
    send(
        &mut client,
        json!({"v":1,"op":"write","id":2,"connection":1,"data":STANDARD.encode(bytes)}),
    )
    .await;
    assert_eq!(receive(&mut client).await["count"], bytes.len());
    let mut received = Vec::new();
    let mut id = 2_u32;
    while received.len() < bytes.len() {
        id += 1;
        send(
            &mut client,
            json!({"v":1,"op":"read","id":id,"connection":1,"limit":bytes.len()}),
        )
        .await;
        received.extend(
            STANDARD
                .decode(receive(&mut client).await["data"].as_str().unwrap())
                .unwrap(),
        );
    }
    assert_eq!(received, bytes);
    drop(client);
    let report = task.await.unwrap().unwrap();
    assert_eq!(report.account, account);
    assert_eq!(report.requests, u64::from(id));
    assert_eq!(stack.stats().flows_active, 0);
    proxy.closed().await;
    assert_eq!(proxy.targets().await, [REMOTE]);
    let mut independent = outside.connect(REMOTE).await.unwrap();
    independent.write_all(b"still online").await.unwrap();
    let mut answer = [0; 12];
    independent.read_exact(&mut answer).await.unwrap();
    assert_eq!(&answer, b"still online");
    outside.close().await;
    stack.shutdown().await;
}

/// Pages choose host names; a name that can't be looked up must not close the whole browser.
#[tokio::test]
async fn a_host_name_that_cannot_be_looked_up_fails_only_its_own_request() {
    let proxy = Proxy::start().await;
    let stack = Arc::new(NetStack::new(NetConfig::new(proxy.config())));
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let (reader, writer) = tokio::io::split(server);
    let task = tokio::spawn(serve_endpoint(
        InstanceId::generate(),
        reader,
        writer,
        Arc::clone(&stack),
        super::Vocabulary::Lan,
        CancellationToken::new(),
    ));
    for (id, host) in [(1, "a!b.example.com"), (2, "a..b"), (3, "ex\u{e4}mple.com")] {
        send(
            &mut client,
            json!({"v":1,"op":"resolve","id":id,"host":host}),
        )
        .await;
        assert_eq!(
            receive(&mut client).await,
            json!({"v":1,"id":id,"ok":false,"error":"invalid"}),
            "{host}"
        );
    }
    send(
        &mut client,
        json!({"v":1,"op":"connect","id":4,"connection":1,"ip":REMOTE.ip(),"port":REMOTE.port()}),
    )
    .await;
    assert_eq!(receive(&mut client).await, json!({"v":1,"id":4,"ok":true}));
    drop(client);
    assert_eq!(task.await.unwrap().unwrap().requests, 4);
    proxy.closed().await;
    stack.shutdown().await;
}

#[tokio::test]
async fn duplicate_request_ids_close_the_endpoint_and_its_proxy_streams() {
    let proxy = Proxy::start().await;
    let stack = Arc::new(NetStack::new(NetConfig::new(proxy.config())));
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let (reader, writer) = tokio::io::split(server);
    let task = tokio::spawn(serve_endpoint(
        InstanceId::generate(),
        reader,
        writer,
        Arc::clone(&stack),
        super::Vocabulary::Lan,
        CancellationToken::new(),
    ));
    connect(&mut client).await;
    send(
        &mut client,
        json!({"v":1,"op":"read","id":1,"connection":1,"limit":8}),
    )
    .await;
    assert_eq!(receive(&mut client).await["error"], "invalid");
    assert!(task.await.unwrap().is_err());
    proxy.closed().await;
    assert_eq!(stack.stats().flows_active, 0);
    stack.shutdown().await;
}

#[tokio::test]
async fn cancellation_closes_idle_tcp_even_when_no_read_is_pending() {
    let proxy = Proxy::start().await;
    let stack = Arc::new(NetStack::new(NetConfig::new(proxy.config())));
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let (reader, writer) = tokio::io::split(server);
    let stop = CancellationToken::new();
    let task = tokio::spawn(serve_endpoint(
        InstanceId::generate(),
        reader,
        writer,
        Arc::clone(&stack),
        super::Vocabulary::Lan,
        stop.clone(),
    ));
    connect(&mut client).await;
    stop.cancel();
    task.await.unwrap().unwrap();
    proxy.closed().await;
    assert_eq!(stack.stats().flows_active, 0);
    stack.shutdown().await;
}

#[tokio::test]
async fn pending_reads_are_bounded_and_eof_cancels_every_waiter() {
    let proxy = Proxy::start().await;
    let stack = Arc::new(NetStack::new(NetConfig::new(proxy.config())));
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let (reader, writer) = tokio::io::split(server);
    let task = tokio::spawn(serve_endpoint(
        InstanceId::generate(),
        reader,
        writer,
        Arc::clone(&stack),
        super::Vocabulary::Lan,
        CancellationToken::new(),
    ));
    connect(&mut client).await;
    for id in 2..=258 {
        send(
            &mut client,
            json!({"v":1,"op":"read","id":id,"connection":1,"limit":8}),
        )
        .await;
    }
    assert_eq!(receive(&mut client).await["error"], "unavailable");
    drop(client);
    task.await.unwrap().unwrap();
    proxy.closed().await;
    assert_eq!(stack.stats().flows_active, 0);
    stack.shutdown().await;
}

#[tokio::test]
async fn rejects_oversized_or_non_ipv4_requests_before_dialing() {
    for payload in [
        None,
        Some(json!({"v":1,"op":"connect","id":1,"connection":1,"ip":"::1","port":443})),
        Some(json!({"v":1,"op":"udp","id":1,"ip":"1.1.1.1","port":53})),
    ] {
        let proxy = Proxy::start().await;
        let stack = Arc::new(NetStack::new(NetConfig::new(proxy.config())));
        let (mut client, server) = tokio::io::duplex(64 * 1024);
        let (reader, writer) = tokio::io::split(server);
        let task = tokio::spawn(serve_endpoint(
            InstanceId::generate(),
            reader,
            writer,
            Arc::clone(&stack),
            super::Vocabulary::Lan,
            CancellationToken::new(),
        ));
        if let Some(payload) = payload {
            send(&mut client, payload).await;
        } else {
            client.write_u32(65_537).await.unwrap();
        }
        assert!(task.await.unwrap().is_err());
        assert!(proxy.targets().await.is_empty());
        assert_eq!(stack.stats().flows_active, 0);
        stack.shutdown().await;
    }
}

#[tokio::test]
async fn legacy_or_unverified_core_endpoints_cannot_use_local_routes() {
    let proxy = Proxy::start().await;
    let stack = Arc::new(NetStack::new(NetConfig::new(proxy.config())));
    let (mut client, server) = tokio::io::duplex(64 * 1024);
    let (reader, writer) = tokio::io::split(server);
    let task = tokio::spawn(serve_endpoint(
        InstanceId::generate(),
        reader,
        writer,
        Arc::clone(&stack),
        super::Vocabulary::Lan,
        CancellationToken::new(),
    ));
    send(&mut client, json!({"v":1,"op":"local_check","id":1,"destination":{"target":"host","port":3000},"source":{"kind":"browser_navigation"}})).await;
    assert_eq!(receive(&mut client).await["error"], "rejected");
    send(
        &mut client,
        json!({"v":1,"op":"local_connect","policy_revision":1,"id":2,"connection":1,"target":"host","port":3000}),
    )
    .await;
    assert_eq!(receive(&mut client).await["error"], "rejected");
    send(
        &mut client,
        json!({"v":1,"op":"connect","id":3,"connection":2,"ip":"127.0.0.1","port":3000}),
    )
    .await;
    assert_eq!(receive(&mut client).await["error"], "rejected");
    drop(client);
    task.await.unwrap().unwrap();
    assert!(proxy.targets().await.is_empty());
    stack.shutdown().await;
}

#[tokio::test]
async fn lan_off_reaches_only_cores_that_know_the_name() {
    for (vocabulary, expected) in [
        (super::Vocabulary::Lan, "lan_off"),
        (super::Vocabulary::Original, "rejected"),
    ] {
        let proxy = Proxy::start().await;
        let stack = Arc::new(NetStack::new(NetConfig::new(proxy.config())));
        let (mut client, server) = tokio::io::duplex(64 * 1024);
        let (reader, writer) = tokio::io::split(server);
        let task = tokio::spawn(serve_endpoint(
            InstanceId::generate(),
            reader,
            writer,
            Arc::clone(&stack),
            vocabulary,
            CancellationToken::new(),
        ));
        send(
            &mut client,
            json!({"v":1,"op":"connect","id":1,"connection":1,"ip":"10.98.1.110","port":80}),
        )
        .await;
        assert_eq!(
            receive(&mut client).await,
            json!({"v":1,"id":1,"ok":false,"error":expected})
        );
        send(
            &mut client,
            json!({"v":1,"op":"connect","id":2,"connection":2,"ip":"127.0.0.1","port":80}),
        )
        .await;
        assert_eq!(
            receive(&mut client).await,
            json!({"v":1,"id":2,"ok":false,"error":"rejected"})
        );
        drop(client);
        task.await.unwrap().unwrap();
        assert!(proxy.targets().await.is_empty());
        stack.shutdown().await;
    }
}
