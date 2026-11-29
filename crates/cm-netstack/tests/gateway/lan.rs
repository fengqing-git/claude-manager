//! LAN access: private destinations reached from this computer instead of the proxy.

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;

use cm_netstack::{RejectReason, Traffic};
use smoltcp::socket::tcp;

use crate::harness::frames;
use crate::harness::*;

const NAS: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 20);
const ROUTER: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 1);
const TAILNET: Ipv4Addr = Ipv4Addr::new(100, 101, 102, 103);

async fn lan_vm(enabled: bool) -> (Vm, Arc<FakeLan>) {
    let vm = vm().await;
    let lan = FakeLan::new();
    vm.stack.set_lan_connector(Arc::clone(&lan) as _);
    vm.stack.set_lan_access(enabled);
    (vm, lan)
}

async fn wait_unreachable(vm: &mut Vm, code: u8) -> bool {
    vm.guest
        .run_until(5 * SECOND, |guest| {
            guest
                .received
                .iter()
                .any(|frame| frames::parse_unreachable(frame).is_some_and(|u| u.code == code))
        })
        .await
}

fn echo_replies_from(guest: &Guest, from: Ipv4Addr) -> usize {
    guest
        .received
        .iter()
        .filter(|frame| frames::is_echo_reply(frame))
        .filter_map(|frame| frames::parse_ipv4_src(frame))
        .filter(|src| *src == from)
        .count()
}

#[tokio::test]
async fn private_destinations_stay_blocked_while_lan_access_is_off() {
    let (mut vm, lan) = lan_vm(false).await;
    assert!(!vm.stack.lan_access());
    let dst = SocketAddrV4::new(NAS, 22);
    lan.echo_tcp(dst).await;
    let handle = vm.guest.connect(dst);
    assert!(wait_unreachable(&mut vm, 13).await);
    assert_ne!(vm.guest.state(handle), tcp::State::Established);
    assert!(lan.dials().is_empty());
    assert!(vm.socks.connects().is_empty());
    assert_eq!(
        vm.stack.stats().connect_fail[RejectReason::Blocked.index()],
        1
    );
}

#[tokio::test]
async fn relays_tcp_from_this_computer_and_counts_it_apart_from_the_proxy() {
    let (mut vm, lan) = lan_vm(true).await;
    for dst in [SocketAddrV4::new(NAS, 22), SocketAddrV4::new(TAILNET, 8080)] {
        lan.echo_tcp(dst).await;
        let handle = vm.guest.open(dst).await;
        vm.guest.echo_round_trip(handle, b"hello from linux").await;
    }
    assert_eq!(
        lan.dials(),
        [SocketAddrV4::new(NAS, 22), SocketAddrV4::new(TAILNET, 8080)]
    );
    assert!(
        vm.socks.connects().is_empty(),
        "LAN traffic reached the proxy"
    );
    let stats = vm.stack.stats();
    assert_eq!((stats.lan_bytes_up, stats.lan_bytes_down), (32, 32));
    assert_eq!(stats.lan_tcp_total, 2);
    assert_eq!((stats.bytes_up, stats.bytes_down), (0, 0));
    assert_eq!(vm.stack.traffic(), Traffic::default());
}

#[tokio::test]
async fn bulk_transfer_keeps_its_bytes_intact() {
    let (mut vm, lan) = lan_vm(true).await;
    let dst = SocketAddrV4::new(NAS, 445);
    lan.echo_tcp(dst).await;
    let handle = vm.guest.open(dst).await;
    let payload: Vec<u8> = (0..3 * 1024 * 1024).map(|i: u32| (i % 251) as u8).collect();
    for chunk in payload.chunks(256 * 1024) {
        vm.guest.echo_round_trip(handle, chunk).await;
    }
    let stats = vm.stack.stats();
    assert_eq!(stats.lan_bytes_up, payload.len() as u64);
    assert_eq!(stats.lan_bytes_down, payload.len() as u64);
}

#[tokio::test]
async fn public_destinations_still_go_through_the_proxy() {
    let (mut vm, lan) = lan_vm(true).await;
    let dst = public(40, 443);
    let handle = vm.guest.open(dst).await;
    vm.guest.echo_round_trip(handle, b"internet").await;
    assert_eq!(vm.socks.connects(), [dst]);
    assert!(lan.dials().is_empty());
}

#[tokio::test]
async fn loopback_link_local_and_the_gateway_subnet_never_open() {
    let (mut vm, lan) = lan_vm(true).await;
    for (i, dst) in [
        SocketAddrV4::new(Ipv4Addr::new(169, 254, 169, 254), 80),
        SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 1), 22),
        SocketAddrV4::new(Ipv4Addr::new(10, 98, 0, 7), 22),
        SocketAddrV4::new(Ipv4Addr::new(198, 18, 0, 1), 80),
        SocketAddrV4::new(NAS, 0),
    ]
    .into_iter()
    .enumerate()
    {
        let src = SocketAddrV4::new(GUEST_IP, 30_000 + u16::try_from(i).expect("few"));
        vm.guest
            .send_raw(frames::tcp_syn(GUEST_MAC, GW_MAC, src, dst))
            .await;
    }
    let stack = &vm.stack;
    let blocked = || stack.stats().connect_fail[RejectReason::Blocked.index()];
    assert!(vm.guest.run_until(5 * SECOND, |_| blocked() == 5).await);
    vm.guest.idle(Duration::from_millis(200)).await;
    assert!(lan.dials().is_empty(), "dialed {:?}", lan.dials());
    assert!(vm.socks.connects().is_empty());
}

#[tokio::test]
async fn refused_and_unreachable_lan_hosts_answer_like_a_real_network() {
    let (mut vm, lan) = lan_vm(true).await;
    let refused = SocketAddrV4::new(NAS, 9);
    let handle = vm.guest.connect(refused);
    assert!(vm.guest.wait_state(handle, tcp::State::Closed).await);

    let gone = Ipv4Addr::new(10, 1, 2, 3);
    lan.set_unreachable(gone);
    let _ = vm.guest.connect(SocketAddrV4::new(gone, 80));
    assert!(
        wait_unreachable(&mut vm, 1).await,
        "no ICMP host unreachable"
    );
    let stats = vm.stack.stats();
    assert_eq!(stats.connect_fail[RejectReason::Refused.index()], 1);
    assert_eq!(stats.connect_fail[RejectReason::HostUnreachable.index()], 1);
}

#[tokio::test]
async fn turning_lan_access_off_resets_lan_connections_only() {
    let (mut vm, lan) = lan_vm(true).await;
    let nas = SocketAddrV4::new(NAS, 22);
    lan.echo_tcp(nas).await;
    let local = vm.guest.open(nas).await;
    let internet = vm.guest.open(public(41, 443)).await;

    vm.stack.set_lan_access(false);
    assert!(vm.guest.wait_state(local, tcp::State::Closed).await);
    vm.guest.echo_round_trip(internet, b"still here").await;

    let _ = vm.guest.connect(SocketAddrV4::new(NAS, 23));
    assert!(wait_unreachable(&mut vm, 13).await);
    assert_eq!(lan.dials(), [nas]);
}

#[tokio::test]
async fn switching_proxies_keeps_lan_connections() {
    let (mut vm, lan) = lan_vm(true).await;
    let nas = SocketAddrV4::new(NAS, 22);
    lan.echo_tcp(nas).await;
    let local = vm.guest.open(nas).await;
    let internet = vm.guest.open(public(42, 443)).await;

    vm.stack.set_proxy(vm.socks.config());
    assert!(vm.guest.wait_state(internet, tcp::State::Closed).await);
    vm.guest.echo_round_trip(local, b"unaffected").await;
}

#[tokio::test]
async fn dns_over_tcp_to_a_lan_server_stays_with_the_gateway() {
    let (mut vm, lan) = lan_vm(true).await;
    let dst = SocketAddrV4::new(ROUTER, 53);
    lan.echo_tcp(dst).await;
    let handle = vm.guest.connect(dst);
    assert!(vm.guest.wait_state(handle, tcp::State::Established).await);
    assert!(lan.dials().is_empty(), "DNS left through the LAN");
}

#[tokio::test]
async fn relays_udp_both_ways() {
    let (mut vm, lan) = lan_vm(true).await;
    let dst = SocketAddrV4::new(NAS, 9000);
    lan.echo_udp(dst).await;
    for round in 0..3u8 {
        let payload = [b'u', b'd', b'p', round];
        let reply = vm.udp_exchange(dst, 40_000, &payload).await;
        assert_eq!(reply.as_deref(), Some(&payload[..]), "round {round}");
        vm.guest.received.clear();
    }
    let stats = vm.stack.stats();
    assert_eq!(stats.lan_udp_total, 1, "one flow carries all rounds");
    assert_eq!((stats.lan_bytes_up, stats.lan_bytes_down), (12, 12));
    assert_eq!(lan.dials(), [dst]);
}

#[tokio::test]
async fn udp_to_the_lan_is_refused_while_off_and_dns_is_never_relayed() {
    let (mut vm, lan) = lan_vm(false).await;
    let dst = SocketAddrV4::new(NAS, 9000);
    lan.echo_udp(dst).await;
    vm.send_udp(dst, 40_001, b"nope").await;
    assert!(wait_unreachable(&mut vm, 3).await);

    vm.stack.set_lan_access(true);
    let query = dns_query(7, "example.com.", hickory_proto::rr::RecordType::A, false);
    vm.send_udp(SocketAddrV4::new(ROUTER, 53), 40_002, &query)
        .await;
    let _ = vm.dns_reply(40_002).await;
    assert!(lan.dials().is_empty(), "DNS left through the LAN");
}

#[tokio::test]
async fn pings_lan_hosts_from_this_computer() {
    let (mut vm, lan) = lan_vm(false).await;
    lan.answer_pings(ROUTER);
    let ping = |dst| frames::echo_request(GUEST_MAC, GW_MAC, GUEST_IP, dst);
    vm.guest.send_raw(ping(ROUTER)).await;
    vm.guest.idle(Duration::from_millis(200)).await;
    assert_eq!(echo_replies_from(&vm.guest, ROUTER), 0);
    assert!(lan.pings().is_empty(), "pinged while LAN access was off");

    vm.stack.set_lan_access(true);
    vm.guest.send_raw(ping(ROUTER)).await;
    assert!(
        vm.guest
            .run_until(5 * SECOND, |guest| echo_replies_from(guest, ROUTER) == 1)
            .await
    );
    vm.guest.send_raw(ping(NAS)).await;
    vm.guest.send_raw(ping(Ipv4Addr::new(1, 1, 1, 1))).await;
    vm.guest.idle(Duration::from_millis(200)).await;
    assert_eq!(echo_replies_from(&vm.guest, NAS), 0, "NAS does not answer");
    assert_eq!(lan.pings(), [ROUTER, NAS], "the internet is never pinged");
    assert_eq!(vm.stack.stats().lan_pings, 2);
}

#[tokio::test]
async fn bursts_of_new_lan_connections_are_rate_limited() {
    let (mut vm, _lan) = lan_vm(true).await;
    let dst = SocketAddrV4::new(NAS, 9);
    for port in 0..700u16 {
        let src = SocketAddrV4::new(GUEST_IP, 20_000 + port);
        vm.guest
            .send_raw(frames::tcp_syn(GUEST_MAC, GW_MAC, src, dst))
            .await;
    }
    let stack = &vm.stack;
    let fail = |reason: RejectReason| stack.stats().connect_fail[reason.index()];
    let settled = || fail(RejectReason::Refused) + fail(RejectReason::LanRateLimit) >= 700;
    assert!(vm.guest.run_until(10 * SECOND, |_| settled()).await);
    let limited = fail(RejectReason::LanRateLimit);
    assert!((100..=200).contains(&limited), "{limited} rate limited");
}
