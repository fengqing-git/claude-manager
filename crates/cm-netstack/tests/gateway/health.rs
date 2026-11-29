use std::sync::Arc;
use std::time::Duration;

use cm_netstack::{FrameLink, LinkSpec, NetConfig, NetStack, ProxyHealth, RejectReason};
use smoltcp::socket::tcp;
use tokio::sync::{Semaphore, watch};

use crate::harness::*;

async fn wait_health(
    vm: &mut Vm,
    health: &mut watch::Receiver<ProxyHealth>,
    wanted: ProxyHealth,
) -> bool {
    vm.guest
        .run_until(10 * SECOND, |_| *health.borrow_and_update() == wanted)
        .await
}

/// Three connections whose handshake the proxy aborts: three proxy faults.
async fn break_proxy(vm: &mut Vm) {
    vm.socks.set_mode(Mode::CloseMidHandshake);
    let mut health = vm.stack.health();
    let attempts: Vec<_> = (1..=3)
        .map(|port| vm.guest.connect(public(60, port)))
        .collect();
    assert!(wait_health(vm, &mut health, ProxyHealth::Down).await);
    // Stop the guest from retrying them.
    for handle in attempts {
        vm.guest.tcp(handle).abort();
    }
    vm.guest.idle(std::time::Duration::from_millis(50)).await;
    vm.guest.received.clear();
}

#[tokio::test]
async fn three_proxy_faults_mark_the_proxy_down_without_touching_existing_flows() {
    let mut vm = vm().await;
    let mut health = vm.stack.health();
    let existing = vm.guest.open(public(61, 443)).await;
    vm.guest.echo_round_trip(existing, b"before").await;
    assert_eq!(*health.borrow_and_update(), ProxyHealth::Healthy);

    break_proxy(&mut vm).await;
    vm.guest
        .echo_round_trip(existing, b"still streaming while down")
        .await;

    // New connections fail at once and never reach the proxy.
    let accepted = vm.socks.accepted();
    let refused = vm.guest.connect(public(62, 443));
    let found = vm
        .guest
        .run_until(5 * SECOND, |guest| {
            guest
                .received
                .iter()
                .filter_map(|frame| frames::parse_unreachable(frame))
                .any(|u| u.code == 0)
        })
        .await;
    assert!(found);
    assert_eq!(vm.socks.accepted(), accepted);
    assert_eq!(vm.guest.state(refused), tcp::State::SynSent);
    assert_eq!(
        vm.stack.stats().connect_fail[RejectReason::ProxyDown.index()],
        1
    );

    vm.socks.set_mode(Mode::Normal);
    vm.stack.probe().await.expect("proxy works again");
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Healthy);
    let fresh = vm.guest.open(public(63, 443)).await;
    vm.guest.echo_round_trip(fresh, b"after recovery").await;
    vm.guest
        .echo_round_trip(existing, b"and the old one too")
        .await;
}

#[tokio::test]
async fn the_prober_recovers_without_help() {
    let mut vm = vm().await;
    break_proxy(&mut vm).await;
    vm.socks.set_mode(Mode::Normal);
    let mut health = vm.stack.health();
    // The first probe follows one second after going down.
    assert!(wait_health(&mut vm, &mut health, ProxyHealth::Healthy).await);
    assert!(
        vm.socks.connects().contains(&RESOLVER_1),
        "probe targets the first resolver"
    );
}

#[tokio::test]
async fn rejected_credentials_mark_auth_failed_until_reconfigured() {
    let socks = MockSocks::start(Some(("user", "right"))).await;
    let mut wrong = socks.config();
    if let Some(auth) = wrong.auth.as_mut() {
        auth.password = "wrong".to_owned().into();
    }
    let stack = NetStack::new(NetConfig::new(wrong));
    let (gateway_side, guest_side) = FrameLink::memory_pair(1500);
    let link = stack
        .attach(LinkSpec::vm("vm", GW_MAC.0), gateway_side)
        .expect("valid link");
    let guest = Guest::new(guest_side, GUEST_MAC, GUEST_IP, GW_IP);
    let mut vm = Vm {
        stack,
        socks,
        resolver: MockResolver::new(),
        guest,
        link,
    };
    let mut health = vm.stack.health();
    vm.guest.connect(public(64, 443));
    assert!(wait_health(&mut vm, &mut health, ProxyHealth::AuthFailed).await);
    assert_eq!(vm.unreachables()[0].code, 0);

    let accepted = vm.socks.accepted();
    vm.guest.connect(public(64, 444));
    vm.guest.idle(Duration::from_millis(200)).await;
    assert_eq!(vm.socks.accepted(), accepted, "kept trying bad credentials");

    vm.stack.set_proxy(vm.socks.config());
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Unknown);
    let handle = vm.guest.open(public(65, 443)).await;
    vm.guest.echo_round_trip(handle, b"authenticated").await;
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Healthy);
}

#[tokio::test]
async fn set_proxy_resets_every_flow_and_flushes_dns() {
    let mut vm = vm().await;
    vm.resolver
        .add("example.com", &[std::net::Ipv4Addr::new(93, 184, 216, 34)]);
    vm.dns(
        &dns_query(1, "example.com.", hickory_proto::rr::RecordType::A, false),
        11001,
    )
    .await;
    let first = vm.guest.open(public(66, 1)).await;
    let second = vm.guest.open(public(66, 2)).await;
    let gate = Arc::new(Semaphore::new(0));
    let pending_dst = public(66, 3);
    vm.socks
        .script(pending_dst, Script::Gate(gate, Box::new(Script::Echo)));
    let pending = vm.guest.connect(pending_dst);
    assert!(
        vm.until(5 * SECOND, |s| s.connects_to(pending_dst) == 1)
            .await
    );

    vm.stack.set_proxy(vm.socks.config());
    let all_reset = vm
        .guest
        .run_until(5 * SECOND, |guest| {
            [first, second, pending]
                .iter()
                .all(|&handle| guest.state(handle) == tcp::State::Closed)
        })
        .await;
    assert!(all_reset, "flows survived a proxy change");
    assert!(vm.until(5 * SECOND, |s| s.open_connections() == 0).await);

    vm.dns(
        &dns_query(2, "example.com.", hickory_proto::rr::RecordType::A, false),
        11002,
    )
    .await;
    assert_eq!(vm.resolver.queries(), 2, "cache survived a proxy change");
    let fresh = vm.guest.open(public(66, 4)).await;
    vm.guest.echo_round_trip(fresh, b"new proxy").await;
}
