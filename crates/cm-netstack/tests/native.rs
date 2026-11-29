//! Native IPC network paths use real loopback SOCKS sockets; no test reaches the internet.
#![allow(clippy::unwrap_used)]

#[allow(dead_code)]
#[path = "gateway/harness/resolver.rs"]
mod resolver;
#[allow(dead_code)]
#[path = "gateway/harness/socks.rs"]
mod socks;

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;

use cm_netstack::{DnsConfig, NativeError, NetConfig, NetStack};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use resolver::MockResolver;
use socks::{MockSocks, Script};

const WAIT: Duration = Duration::from_secs(3);
const REMOTE: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(93, 184, 216, 34), 443);

async fn fixture() -> (NetStack, MockSocks, Arc<MockResolver>) {
    let proxy = MockSocks::start(Some(("native-test", "local-only"))).await;
    let resolver = MockResolver::new();
    resolver.add("native.example", &[*REMOTE.ip()]);
    for destination in DnsConfig::default().resolvers {
        proxy.script(destination, Script::Dns(Arc::clone(&resolver)));
    }
    (
        NetStack::new(NetConfig::new(proxy.config())),
        proxy,
        resolver,
    )
}

#[tokio::test]
async fn resolves_through_the_shared_dns_cache_and_counts_transferred_bytes() {
    let (stack, proxy, resolver) = fixture().await;
    let first = stack.native();
    let second = stack.native();
    assert_eq!(
        first.resolve_ipv4("Native.Example.").await.unwrap(),
        [*REMOTE.ip()]
    );
    assert_eq!(
        second.resolve_ipv4("native.example").await.unwrap(),
        [*REMOTE.ip()]
    );
    assert_eq!(resolver.queries(), 1);
    assert_eq!(stack.stats().dns_hits, 1);
    assert_eq!(proxy.connects(), [DnsConfig::default().resolvers[0]]);
    let mut stream = first.connect(REMOTE).await.unwrap();
    let opaque_tls_bytes = b"\x16\x03\x03\x00\x06\x00tls\xff\x80";
    stream.write_all(opaque_tls_bytes).await.unwrap();
    let mut echoed = vec![0; opaque_tls_bytes.len()];
    stream.read_exact(&mut echoed).await.unwrap();
    assert_eq!(echoed, opaque_tls_bytes);
    assert_eq!(
        stack.traffic().up,
        opaque_tls_bytes.len() as u64 + stack.stats().dns_bytes_up
    );
    assert_eq!(
        stack.traffic().down,
        opaque_tls_bytes.len() as u64 + stack.stats().dns_bytes_down
    );
    assert_eq!(proxy.connects_to(REMOTE), 1);
    first.close().await;
    second.close().await;
    assert_eq!(stack.stats().flows_active, 0);
    stack.shutdown().await;
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
}

#[tokio::test]
async fn changing_or_clearing_the_proxy_resets_existing_and_pending_streams() {
    let (stack, first, _) = fixture().await;
    let second = MockSocks::start(None).await;
    let channel = stack.native();
    let mut old = channel.connect(REMOTE).await.unwrap();
    old.write_all(b"before").await.unwrap();
    let mut bytes = [0; 6];
    old.read_exact(&mut bytes).await.unwrap();
    stack.set_proxy(second.config());
    assert!(old.read(&mut bytes).await.is_err());
    assert!(
        first
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
    let mut next = channel.connect(REMOTE).await.unwrap();
    next.write_all(b"after!").await.unwrap();
    next.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes, b"after!");
    assert_eq!(first.connects_to(REMOTE), 1);
    assert_eq!(second.connects_to(REMOTE), 1);
    stack.clear_proxy();
    assert!(next.write_all(b"no fallback").await.is_err());
    assert!(matches!(
        channel.connect(REMOTE).await,
        Err(NativeError::Unavailable)
    ));
    assert!(matches!(
        channel.resolve_ipv4("native.example").await,
        Err(NativeError::Unavailable)
    ));
    assert!(
        second
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
    stack.set_proxy(first.config());
    drop(channel.connect(REMOTE).await.unwrap());
    channel.close().await;
    stack.shutdown().await;
}

#[tokio::test]
async fn a_proxy_change_cancels_a_connect_already_waiting_for_a_reply() {
    let (stack, proxy, _) = fixture().await;
    proxy.script(REMOTE, Script::Hang);
    let channel = stack.native();
    let connecting = channel.clone();
    let request = tokio::spawn(async move { connecting.connect(REMOTE).await });
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.connects_to(REMOTE) == 1)
            .await
    );
    stack.clear_proxy();
    assert!(matches!(request.await.unwrap(), Err(NativeError::Reset)));
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
    channel.close().await;
    assert_eq!(stack.stats().flows_active, 0);
    stack.shutdown().await;
}

#[tokio::test]
async fn closing_one_channel_leaves_the_other_channel_and_account_online() {
    let (stack, proxy, _) = fixture().await;
    let first = stack.native();
    let second = stack.native();
    let mut closed = first.connect(REMOTE).await.unwrap();
    let mut retained = second.connect(REMOTE).await.unwrap();
    first.close().await;
    assert!(closed.write_all(b"closed").await.is_err());
    assert!(matches!(
        first.connect(REMOTE).await,
        Err(NativeError::Closed)
    ));
    retained.write_all(b"retained").await.unwrap();
    let mut bytes = [0; 8];
    retained.read_exact(&mut bytes).await.unwrap();
    assert_eq!(&bytes, b"retained");
    assert_eq!(stack.stats().flows_active, 1);
    second.close().await;
    assert_eq!(stack.stats().flows_active, 0);
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
    stack.shutdown().await;
}

#[tokio::test]
async fn channels_share_the_account_flow_limit_and_reject_private_targets() {
    let proxy = MockSocks::start(None).await;
    let mut config = NetConfig::new(proxy.config());
    config.limits.max_flows = 1;
    let stack = NetStack::new(config);
    let first = stack.native();
    let second = stack.native();
    let _held = first.connect(REMOTE).await.unwrap();
    assert!(matches!(
        second.connect(REMOTE).await,
        Err(NativeError::Limit)
    ));
    for ip in ["127.0.0.1", "169.254.169.254"] {
        assert!(matches!(
            second
                .connect(SocketAddrV4::new(ip.parse().unwrap(), 443))
                .await,
            Err(NativeError::Rejected)
        ));
    }
    for ip in ["10.0.0.1", "192.168.1.1"] {
        assert!(matches!(
            second
                .connect(SocketAddrV4::new(ip.parse().unwrap(), 443))
                .await,
            Err(NativeError::LanOff)
        ));
    }
    assert!(matches!(
        second.resolve_ipv4("::1").await,
        Err(NativeError::InvalidHost)
    ));
    assert!(matches!(
        second.resolve_ipv4("127.0.0.1").await,
        Err(NativeError::Rejected)
    ));
    assert_eq!(proxy.connects_to(REMOTE), 1);
    first.close().await;
    drop(second.connect(REMOTE).await.unwrap());
    second.close().await;
    stack.shutdown().await;
}

#[tokio::test]
async fn stack_shutdown_closes_a_stream_and_native_channel_drop_closes_its_socket() {
    let (stack, proxy, _) = fixture().await;
    let channel = stack.native();
    let mut stream = channel.connect(REMOTE).await.unwrap();
    drop(channel);
    assert!(stream.write_all(b"closed").await.is_err());
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
    let channel = stack.native();
    let mut stream = channel.connect(REMOTE).await.unwrap();
    stack.shutdown().await;
    assert!(stream.write_all(b"shutdown").await.is_err());
    assert!(matches!(
        channel.connect(REMOTE).await,
        Err(NativeError::Closed)
    ));
    assert_eq!(stack.stats().flows_active, 0);
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
}

#[tokio::test]
async fn switching_proxy_cancels_pending_dns_and_does_not_reuse_the_old_answer() {
    let (stack, first, _) = fixture().await;
    let resolver_address = DnsConfig::default().resolvers[0];
    first.script(resolver_address, Script::Hang);
    let second = MockSocks::start(None).await;
    let resolver = MockResolver::new();
    resolver.add("native.example", &[Ipv4Addr::new(1, 1, 1, 1)]);
    for destination in DnsConfig::default().resolvers {
        second.script(destination, Script::Dns(Arc::clone(&resolver)));
    }
    let channel = stack.native();
    let pending = channel.clone();
    let request = tokio::spawn(async move { pending.resolve_ipv4("native.example").await });
    assert!(
        first
            .wait_for(WAIT, |proxy| proxy.connects_to(resolver_address) == 1)
            .await
    );
    stack.set_proxy(second.config());
    assert!(matches!(request.await.unwrap(), Err(NativeError::Reset)));
    assert_eq!(
        channel.resolve_ipv4("native.example").await.unwrap(),
        [Ipv4Addr::new(1, 1, 1, 1)]
    );
    assert_eq!(resolver.queries(), 1);
    assert!(
        first
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
    channel.close().await;
    stack.shutdown().await;
}

#[tokio::test]
async fn no_proxy_and_private_dns_answers_never_open_a_target_connection() {
    let proxy = MockSocks::start(None).await;
    let stack = NetStack::new(NetConfig::without_proxy());
    let channel = stack.native();
    assert!(matches!(
        channel.resolve_ipv4("native.example").await,
        Err(NativeError::Unavailable)
    ));
    assert!(matches!(
        channel.connect(REMOTE).await,
        Err(NativeError::Unavailable)
    ));
    assert_eq!(proxy.accepted(), 0);
    let resolver = MockResolver::new();
    resolver.add("native.example", &[*REMOTE.ip(), Ipv4Addr::LOCALHOST]);
    for destination in DnsConfig::default().resolvers {
        proxy.script(destination, Script::Dns(Arc::clone(&resolver)));
    }
    stack.set_proxy(proxy.config());
    assert!(matches!(
        channel.resolve_ipv4("native.example").await,
        Err(NativeError::Rejected)
    ));
    assert_eq!(proxy.connects_to(REMOTE), 0);
    channel.close().await;
    stack.shutdown().await;
}

#[tokio::test]
async fn close_waits_for_a_pending_connect_to_release_its_socket() {
    let (stack, proxy, _) = fixture().await;
    proxy.script(REMOTE, Script::Hang);
    let channel = stack.native();
    let connecting = channel.clone();
    let request = tokio::spawn(async move { connecting.connect(REMOTE).await });
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.connects_to(REMOTE) == 1)
            .await
    );
    channel.close().await;
    assert!(matches!(request.await.unwrap(), Err(NativeError::Closed)));
    assert_eq!(stack.stats().flows_active, 0);
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
    stack.shutdown().await;
}

#[tokio::test]
async fn half_close_delivers_all_buffered_response_bytes_before_eof() {
    let (stack, _proxy, _resolver) = fixture().await;
    let channel = stack.native();
    let mut stream = channel.connect(REMOTE).await.unwrap();
    stream.write_all(b"complete response").await.unwrap();
    stream.shutdown().await.unwrap();
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.unwrap();
    assert_eq!(answer, b"complete response");
    channel.close().await;
    stack.shutdown().await;
}

#[tokio::test]
async fn stack_shutdown_waits_for_native_pending_connections() {
    let (stack, proxy, _) = fixture().await;
    proxy.script(REMOTE, Script::Hang);
    let channel = stack.native();
    let connecting = channel.clone();
    let request = tokio::spawn(async move { connecting.connect(REMOTE).await });
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.connects_to(REMOTE) == 1)
            .await
    );
    stack.shutdown().await;
    assert!(matches!(request.await.unwrap(), Err(NativeError::Closed)));
    assert_eq!(stack.stats().flows_active, 0);
    assert!(
        proxy
            .wait_for(WAIT, |proxy| proxy.open_connections() == 0)
            .await
    );
}
