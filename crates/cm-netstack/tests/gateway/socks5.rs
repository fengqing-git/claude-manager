//! The SOCKS5 client against the mock proxy.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::Duration;

use cm_netstack::{ConnectError, ProxyConfig, Rep, Socks5, Stage};
use socket2::SockRef;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::time::Instant;

use crate::harness::*;

#[tokio::test]
async fn connects_with_credentials_and_relays() {
    let socks = MockSocks::start(Some(("alice", "s3cret"))).await;
    let client = Socks5::new(socks.config());
    let mut stream = client.connect(public(100, 443)).await.expect("connected");
    assert!(stream.nodelay().expect("socket option"));
    assert!(SockRef::from(&stream).keepalive().expect("socket option"));
    stream.write_all(b"ping").await.expect("write");
    let mut echoed = [0u8; 4];
    stream.read_exact(&mut echoed).await.expect("read");
    assert_eq!(&echoed, b"ping");
    assert_eq!(socks.connects(), [public(100, 443)]);
}

#[tokio::test]
async fn wrong_credentials_are_an_auth_failure_not_a_proxy_fault() {
    let socks = MockSocks::start(Some(("alice", "s3cret"))).await;
    let mut config = socks.config();
    if let Some(auth) = config.auth.as_mut() {
        auth.password = "nope".to_owned().into();
    }
    let error = Socks5::new(config)
        .connect(public(100, 443))
        .await
        .expect_err("rejected");
    assert!(matches!(error, ConnectError::AuthRejected));
    assert!(error.is_auth_failure() && !error.is_proxy_fault());
    assert!(socks.connects().is_empty());
}

#[tokio::test]
async fn proxy_without_an_acceptable_method() {
    let socks = MockSocks::start(None).await;
    socks.set_mode(Mode::NoAcceptableMethod);
    let error = Socks5::new(socks.config())
        .connect(public(100, 443))
        .await
        .expect_err("refused");
    assert!(matches!(error, ConnectError::NoAcceptableMethod));
}

#[tokio::test]
async fn proxy_closing_mid_handshake_is_a_proxy_fault() {
    let socks = MockSocks::start(None).await;
    socks.set_mode(Mode::CloseMidHandshake);
    let error = Socks5::new(socks.config())
        .connect(public(100, 443))
        .await
        .expect_err("closed");
    assert!(matches!(
        error,
        ConnectError::ProxyIo {
            stage: Stage::Handshake,
            ..
        }
    ));
    assert!(error.is_proxy_fault());
}

#[tokio::test]
async fn unreachable_proxy_is_a_proxy_fault() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("bind");
    let port = listener.local_addr().expect("address").port();
    drop(listener);
    let config = ProxyConfig {
        host: "127.0.0.1".into(),
        port,
        auth: None,
    };
    let error = Socks5::new(config)
        .connect(public(100, 443))
        .await
        .expect_err("nothing listens");
    assert!(matches!(
        error,
        ConnectError::ProxyIo {
            stage: Stage::ProxyTcp,
            ..
        }
    ));
    assert!(error.is_proxy_fault());
}

#[tokio::test]
async fn every_failure_code_is_reported() {
    let socks = MockSocks::start(None).await;
    let client = Socks5::new(socks.config());
    for code in 1..=8u8 {
        let dst = SocketAddrV4::new(Ipv4Addr::new(93, 184, 216, 200), u16::from(code));
        socks.script(dst, Script::Fail(code));
        let error = client.connect(dst).await.expect_err("failure code");
        assert!(
            matches!(error, ConnectError::Reply(rep) if rep == Rep::from_code(code).expect("non-zero")),
            "code {code}: {error:?}"
        );
    }
}

#[tokio::test]
async fn domain_connects_leave_name_resolution_to_the_proxy() {
    let socks = MockSocks::start(None).await;
    let client = Socks5::new(socks.config());
    client
        .connect_domain("claude.ai", 443)
        .await
        .expect("connected by name");
    assert_eq!(socks.domain_connects(), [("claude.ai".to_owned(), 443)]);
    assert!(socks.connects().is_empty());
}

#[tokio::test]
async fn a_silent_proxy_times_out_in_the_handshake() {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .expect("bind");
    let config = ProxyConfig {
        host: "127.0.0.1".into(),
        port: listener.local_addr().expect("address").port(),
        auth: None,
    };
    let client = tokio::spawn(async move { Socks5::new(config).connect(public(100, 443)).await });
    let (mut silent, _) = listener.accept().await.expect("client connected");
    let mut greeting = [0u8; 3];
    silent.read_exact(&mut greeting).await.expect("greeting");
    // The client now waits for our answer; only its timer is left.
    tokio::time::pause();
    let error = client.await.expect("joined").expect_err("timed out");
    assert!(matches!(error, ConnectError::Timeout(Stage::Handshake)));
    assert!(error.is_proxy_fault());
}

#[tokio::test]
async fn proxy_host_names_are_resolved_on_the_host() {
    let socks = MockSocks::start(None).await;
    let mut config = socks.config();
    config.host = "localhost".into();
    let client = Socks5::new(config);
    let started = Instant::now();
    client
        .connect(public(101, 443))
        .await
        .expect("connected by host name");
    client
        .connect(public(101, 444))
        .await
        .expect("resolved address reused");
    assert_eq!(socks.connects().len(), 2);
    // The mock listens on 127.0.0.1 only. Windows offers `[::1]` first and takes about two
    // seconds to say that nothing listens there.
    let elapsed = started.elapsed();
    assert!(elapsed < Duration::from_millis(1500), "{elapsed:?}");
}
