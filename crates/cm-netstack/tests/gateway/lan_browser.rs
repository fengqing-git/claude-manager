//! The account browser's native channel follows the same LAN switch as the guest: private
//! addresses go out from this computer only while it is on, everything else is unchanged.

use std::io;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;

use cm_netstack::{NativeError, NativeStream, NetConfig, NetStack, RejectReason};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use crate::harness::*;

const NAS: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 20), 80);
const INCIDENT: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(10, 98, 1, 110), 80);
const TAILNET: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(100, 101, 102, 103), 8080);

async fn lan_vm(enabled: bool) -> (Vm, Arc<FakeLan>) {
    let vm = vm().await;
    let lan = FakeLan::new();
    vm.stack.set_lan_connector(Arc::clone(&lan) as _);
    vm.stack.set_lan_access(enabled);
    (vm, lan)
}

async fn round_trip(stream: &mut NativeStream, payload: &[u8]) {
    stream.write_all(payload).await.expect("write");
    let mut echoed = vec![0; payload.len()];
    stream.read_exact(&mut echoed).await.expect("read");
    assert_eq!(echoed, payload);
}

fn failures(stack: &NetStack, reason: RejectReason) -> u64 {
    stack.stats().connect_fail[reason.index()]
}

#[tokio::test]
async fn private_addresses_are_refused_as_lan_off_until_the_switch_is_on() {
    let (vm, lan) = lan_vm(false).await;
    for dst in [NAS, INCIDENT, TAILNET] {
        lan.echo_tcp(dst).await;
    }
    let native = vm.stack.native();
    for dst in [NAS, INCIDENT, TAILNET] {
        assert!(matches!(
            native.connect(dst).await,
            Err(NativeError::LanOff)
        ));
    }
    assert!(lan.dials().is_empty());
    assert_eq!(failures(&vm.stack, RejectReason::Blocked), 3);

    vm.stack.set_lan_access(true);
    for dst in [NAS, INCIDENT, TAILNET] {
        let mut stream = native.connect(dst).await.expect("LAN connect");
        round_trip(&mut stream, b"GET /incident HTTP/1.1\r\n\r\n").await;
    }
    assert_eq!(lan.dials(), [NAS, INCIDENT, TAILNET]);
    assert!(
        vm.socks.connects().is_empty(),
        "LAN traffic reached the proxy"
    );
    let stats = vm.stack.stats();
    assert_eq!(stats.lan_tcp_total, 3);
    assert_eq!((stats.lan_bytes_up, stats.lan_bytes_down), (78, 78));
    assert_eq!((vm.stack.traffic().up, vm.stack.traffic().down), (0, 0));
    native.close().await;
    vm.stack.shutdown().await;
}

#[tokio::test]
async fn loopback_link_local_and_reserved_space_stay_blocked_with_the_switch_on() {
    let (vm, lan) = lan_vm(true).await;
    let native = vm.stack.native();
    for ip in [
        "127.0.0.1",
        "169.254.169.254",
        "0.0.0.0",
        "192.0.2.1",
        "224.0.0.251",
        "255.255.255.255",
    ] {
        let dst = SocketAddrV4::new(ip.parse().expect("address"), 80);
        assert!(
            matches!(native.connect(dst).await, Err(NativeError::Rejected)),
            "{ip}"
        );
    }
    assert!(matches!(
        native.connect(SocketAddrV4::new(*NAS.ip(), 0)).await,
        Err(NativeError::Rejected)
    ));
    assert!(lan.dials().is_empty());
    assert!(vm.socks.connects().is_empty());
    native.close().await;
    vm.stack.shutdown().await;
}

#[tokio::test]
async fn public_sites_still_go_only_through_the_proxy_with_the_switch_on() {
    let (vm, lan) = lan_vm(true).await;
    let native = vm.stack.native();
    let site = public(10, 443);
    let mut stream = native.connect(site).await.expect("proxied connect");
    let payload = b"\x16\x03\x03 opaque tls";
    round_trip(&mut stream, payload).await;
    assert_eq!(vm.socks.connects_to(site), 1);
    assert!(lan.dials().is_empty());
    assert_eq!(vm.stack.traffic().up, payload.len() as u64);
    assert_eq!(vm.stack.stats().lan_bytes_up, 0);
    native.close().await;
    vm.stack.shutdown().await;
}

#[tokio::test]
async fn turning_the_switch_off_closes_browser_lan_streams_and_a_proxy_change_does_not() {
    let (vm, lan) = lan_vm(true).await;
    lan.echo_tcp(NAS).await;
    let native = vm.stack.native();
    let mut lan_stream = native.connect(NAS).await.expect("LAN connect");
    let mut proxied = native.connect(public(11, 443)).await.expect("proxied");

    let replacement = MockSocks::start(None).await;
    vm.stack.set_proxy(replacement.config());
    round_trip(&mut lan_stream, b"still open").await;
    assert!(proxied.write_all(b"old proxy").await.is_err());

    vm.stack.set_lan_access(false);
    assert!(lan_stream.write_all(b"switched off").await.is_err());
    assert!(matches!(
        native.connect(NAS).await,
        Err(NativeError::LanOff)
    ));
    assert_eq!(lan.dials(), [NAS]);
    native.close().await;
    vm.stack.shutdown().await;
}

#[tokio::test]
async fn lan_connect_failures_keep_their_cause() {
    let (vm, lan) = lan_vm(true).await;
    let gone = SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 99), 80);
    lan.set_unreachable(*gone.ip());
    let native = vm.stack.native();
    let kind = |result: Result<NativeStream, NativeError>| match result {
        Err(NativeError::Lan(error)) => error.kind(),
        other => panic!("expected a LAN failure, got {:?}", other.err()),
    };
    assert_eq!(
        kind(native.connect(NAS).await),
        io::ErrorKind::ConnectionRefused
    );
    assert_eq!(
        kind(native.connect(gone).await),
        io::ErrorKind::HostUnreachable
    );
    assert_eq!(failures(&vm.stack, RejectReason::Refused), 1);
    assert_eq!(failures(&vm.stack, RejectReason::HostUnreachable), 1);
    assert!(vm.socks.connects().is_empty());
    native.close().await;
    vm.stack.shutdown().await;
}

#[tokio::test]
async fn names_that_resolve_to_private_addresses_follow_the_switch() {
    let (vm, lan) = lan_vm(false).await;
    vm.resolver.add("incident.example", &[*INCIDENT.ip()]);
    vm.resolver
        .add("mixed.example", &[*INCIDENT.ip(), Ipv4Addr::LOCALHOST]);
    vm.resolver.add("loopback.example", &[Ipv4Addr::LOCALHOST]);
    let native = vm.stack.native();
    assert!(matches!(
        native.resolve_ipv4("incident.example").await,
        Err(NativeError::LanOff)
    ));
    assert!(matches!(
        native.resolve_ipv4("10.98.1.110").await,
        Err(NativeError::LanOff)
    ));

    vm.stack.set_lan_access(true);
    assert_eq!(
        native
            .resolve_ipv4("incident.example")
            .await
            .expect("answer"),
        [*INCIDENT.ip()]
    );
    assert_eq!(
        native.resolve_ipv4("10.98.1.110").await.expect("literal"),
        [*INCIDENT.ip()]
    );
    for name in ["mixed.example", "loopback.example", "127.0.0.1"] {
        assert!(
            matches!(native.resolve_ipv4(name).await, Err(NativeError::Rejected)),
            "{name}"
        );
    }
    assert!(lan.dials().is_empty());
    native.close().await;
    vm.stack.shutdown().await;
}

#[tokio::test]
async fn lan_addresses_need_no_proxy_but_everything_else_does() {
    let stack = NetStack::new(NetConfig::without_proxy());
    let lan = FakeLan::new();
    lan.echo_tcp(NAS).await;
    stack.set_lan_connector(Arc::clone(&lan) as _);
    let native = stack.native();
    assert!(matches!(
        native.resolve_ipv4("192.168.1.20").await,
        Err(NativeError::Unavailable)
    ));
    stack.set_lan_access(true);
    assert_eq!(
        native.resolve_ipv4("192.168.1.20").await.expect("literal"),
        [*NAS.ip()]
    );
    let mut stream = native.connect(NAS).await.expect("LAN connect");
    round_trip(&mut stream, b"no proxy needed").await;
    assert!(matches!(
        native.connect(public(12, 443)).await,
        Err(NativeError::Unavailable)
    ));
    assert!(matches!(
        native.resolve_ipv4("8.8.8.8").await,
        Err(NativeError::Unavailable)
    ));
    native.close().await;
    stack.shutdown().await;
}
