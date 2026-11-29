use std::net::Ipv4Addr;

use cm_netstack::{AttachError, FrameLink, LinkSpec, NetEvent};
use hickory_proto::rr::RecordType;
use smoltcp::wire::EthernetAddress;

use crate::harness::*;

#[tokio::test]
async fn shutdown_leaves_no_connection_open_at_the_proxy() {
    let mut vm = vm().await;
    vm.resolver
        .add("example.com", &[Ipv4Addr::new(93, 184, 216, 34)]);
    vm.dns(&dns_query(1, "example.com.", RecordType::A, false), 12001)
        .await;
    for port in 1..=3 {
        let handle = vm.guest.open(public(70, port)).await;
        vm.guest.echo_round_trip(handle, b"busy").await;
    }
    let hung = public(70, 4);
    vm.socks.script(hung, Script::Hang);
    vm.guest.connect(hung);
    assert!(vm.until(5 * SECOND, |s| s.connects_to(hung) == 1).await);
    assert!(
        vm.socks.open_connections() >= 5,
        "DNS, three flows and a pending CONNECT"
    );

    vm.stack.shutdown().await;
    assert!(
        vm.socks
            .wait_for(5 * SECOND, |s| s.open_connections() == 0)
            .await
    );
    let (gateway_side, _) = FrameLink::memory_pair(1500);
    let refused = vm
        .stack
        .attach(LinkSpec::vm("late", GW_MAC.0), gateway_side);
    assert_eq!(refused.err(), Some(AttachError::ShutDown));
}

#[tokio::test]
async fn detaching_one_link_leaves_the_others_running() {
    let mut vm = vm().await;
    let (gateway_side, guest_side) = FrameLink::memory_pair(1500);
    let second_mac = EthernetAddress([2, 0, 0, 0, 1, 2]);
    let second_link = vm
        .stack
        .attach(LinkSpec::vm("second", [2, 0, 0, 0, 1, 1]), gateway_side)
        .expect("second link");
    let mut second = Guest::new(guest_side, second_mac, GUEST_IP, GW_IP);
    let kept = second.open(public(71, 2)).await;

    let dropped = vm.guest.open(public(71, 1)).await;
    vm.guest.echo_round_trip(dropped, b"first link").await;
    assert_eq!(vm.stack.flows().len(), 2);

    let Vm {
        link, socks, stack, ..
    } = vm;
    link.detach().await;
    assert!(
        socks
            .wait_for(5 * SECOND, |s| s.open_connections() == 1)
            .await
    );
    let flows = stack.flows();
    assert_eq!(flows.len(), 1);
    assert_eq!(flows[0].link, "second");
    second
        .echo_round_trip(kept, b"second link unaffected")
        .await;
    drop(second_link);
}

#[tokio::test]
async fn a_closed_link_is_reported_and_cleaned_up() {
    let socks = MockSocks::start(None).await;
    let stack = cm_netstack::NetStack::new(cm_netstack::NetConfig::new(socks.config()));
    let mut events = stack.events();
    let (gateway_side, guest_side) = FrameLink::memory_pair(1500);
    let _link = stack
        .attach(LinkSpec::vm("vm", GW_MAC.0), gateway_side)
        .expect("valid link");
    let mut guest = Guest::new(guest_side, GUEST_MAC, GUEST_IP, GW_IP);
    let handle = guest.open(public(72, 443)).await;
    guest.echo_round_trip(handle, b"alive").await;
    drop(guest);

    let event = tokio::time::timeout(5 * SECOND, async {
        loop {
            if let Ok(NetEvent::LinkDown { link, .. }) = events.recv().await {
                return link;
            }
        }
    })
    .await
    .expect("link down event");
    assert_eq!(event, "vm");
    assert!(
        socks
            .wait_for(5 * SECOND, |s| s.open_connections() == 0)
            .await
    );
    assert!(stack.flows().is_empty());
    assert_eq!(stack.stats().flows_active, 0);
}

#[tokio::test]
async fn flows_are_labelled_with_the_name_the_guest_resolved() {
    let mut vm = vm().await;
    let ip = Ipv4Addr::new(93, 184, 216, 80);
    vm.resolver.add("www.example.com", &[ip]);
    vm.dns(
        &dns_query(2, "www.example.com.", RecordType::A, false),
        12002,
    )
    .await;
    vm.guest.open(std::net::SocketAddrV4::new(ip, 443)).await;
    let flows = vm.stack.flows();
    assert_eq!(flows[0].host_hint.as_deref(), Some("www.example.com"));
}

#[tokio::test]
async fn closed_flows_are_reaped() {
    let mut vm = vm().await;
    let handle = vm.guest.open(public(73, 443)).await;
    vm.guest.echo_round_trip(handle, b"bye").await;
    vm.guest.tcp(handle).close();
    let gone = {
        let stack = &vm.stack;
        vm.guest
            .run_until(5 * SECOND, |_| stack.flows().is_empty())
            .await
    };
    assert!(gone, "flow lingered after both sides closed");
    assert_eq!(vm.stack.stats().flows_active, 0);
    assert!(vm.until(5 * SECOND, |s| s.open_connections() == 0).await);
}
