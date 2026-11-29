use std::net::Ipv4Addr;

use cm_netstack::{FrameLink, LinkSpec, NetConfig, NetStack, ProxyHealth, RejectReason};
use hickory_proto::op::ResponseCode;
use hickory_proto::rr::RecordType;
use smoltcp::socket::tcp;

use crate::harness::*;

/// A guest on a gateway that never had a proxy. The mock proxy runs, but nothing points at it.
async fn vm_without_proxy() -> Vm {
    let socks = MockSocks::start(None).await;
    let stack = NetStack::new(NetConfig::without_proxy());
    let (gateway_side, guest_side) = FrameLink::memory_pair(1500);
    let link = stack
        .attach(LinkSpec::vm("vm", GW_MAC.0), gateway_side)
        .expect("valid link");
    let guest = Guest::new(guest_side, GUEST_MAC, GUEST_IP, GW_IP);
    Vm {
        stack,
        socks,
        resolver: MockResolver::new(),
        guest,
        link,
    }
}

/// Runs the guest until the gateway answers with ICMP 3/0 (network unreachable).
async fn network_unreachable(vm: &mut Vm) -> bool {
    vm.guest
        .run_until(5 * SECOND, |guest| {
            guest
                .received
                .iter()
                .filter_map(|frame| frames::parse_unreachable(frame))
                .any(|unreachable| unreachable.code == 0)
        })
        .await
}

#[tokio::test]
async fn without_a_proxy_nothing_leaves_the_gateway() {
    let mut vm = vm_without_proxy().await;
    assert!(!vm.stack.has_proxy());

    let refused = vm.guest.connect(public(70, 443));
    assert!(network_unreachable(&mut vm).await);
    assert_eq!(vm.guest.state(refused), tcp::State::SynSent);
    assert_eq!(
        vm.stack.stats().connect_fail[RejectReason::NoProxy.index()],
        1
    );

    let reply = vm
        .dns(&dns_query(1, "example.com.", RecordType::A, false), 12001)
        .await;
    assert_eq!(reply.metadata.response_code, ResponseCode::ServFail);
    // Local answers never needed a proxy.
    let local = vm
        .dns(
            &dns_query(2, "example.com.", RecordType::AAAA, false),
            12002,
        )
        .await;
    assert_eq!(local.metadata.response_code, ResponseCode::NoError);

    assert!(vm.stack.probe().await.is_err());
    assert_eq!(*vm.stack.health().borrow(), ProxyHealth::Unknown);
    assert_eq!(vm.socks.accepted(), 0, "nothing was ever dialed");
    assert!(vm.stack.flows().is_empty());
}

#[tokio::test]
async fn clearing_the_proxy_cuts_every_flow_and_forgets_dns() {
    let mut vm = vm().await;
    vm.resolver
        .add("example.com", &[Ipv4Addr::new(93, 184, 216, 34)]);
    vm.dns(&dns_query(1, "example.com.", RecordType::A, false), 12011)
        .await;
    let first = vm.guest.open(public(71, 1)).await;
    let second = vm.guest.open(public(71, 2)).await;
    vm.guest.echo_round_trip(first, b"before").await;

    vm.stack.clear_proxy();
    assert!(!vm.stack.has_proxy());
    let all_reset = vm
        .guest
        .run_until(5 * SECOND, |guest| {
            [first, second]
                .iter()
                .all(|&handle| guest.state(handle) == tcp::State::Closed)
        })
        .await;
    assert!(all_reset, "flows survived losing the proxy");
    assert!(vm.until(5 * SECOND, |s| s.open_connections() == 0).await);

    let accepted = vm.socks.accepted();
    let reply = vm
        .dns(&dns_query(2, "example.com.", RecordType::A, false), 12012)
        .await;
    assert_eq!(
        reply.metadata.response_code,
        ResponseCode::ServFail,
        "the cached answer went with the proxy"
    );
    vm.guest.received.clear();
    vm.guest.connect(public(71, 3));
    assert!(network_unreachable(&mut vm).await);
    assert_eq!(
        vm.socks.accepted(),
        accepted,
        "nothing was dialed without a proxy"
    );
    assert_eq!(vm.resolver.queries(), 1);

    vm.stack.set_proxy(vm.socks.config());
    assert!(vm.stack.has_proxy());
    let fresh = vm.guest.open(public(71, 4)).await;
    vm.guest.echo_round_trip(fresh, b"a proxy again").await;
}
