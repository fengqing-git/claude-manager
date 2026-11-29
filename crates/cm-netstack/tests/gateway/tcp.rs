use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use cm_netstack::{FlowState, Limits, NetEvent, Proto, RejectReason, Traffic};
use smoltcp::socket::tcp;
use tokio::sync::Semaphore;

use crate::harness::frames::{self, TcpInfo};
use crate::harness::*;

fn syn_ack_from(guest: &Guest, dst: SocketAddrV4) -> bool {
    guest
        .received
        .iter()
        .filter_map(|frame| frames::parse_tcp(frame))
        .any(|tcp| tcp.src == dst && tcp.syn && tcp.ack)
}

fn reset_from(guest: &Guest, dst: SocketAddrV4) -> bool {
    guest
        .received
        .iter()
        .filter_map(|frame| frames::parse_tcp(frame))
        .any(|tcp| tcp.src == dst && tcp.rst)
}

fn guest_syn_quote(guest: &Guest, dst: SocketAddrV4) -> Vec<u8> {
    let syn = guest
        .sent
        .iter()
        .find(|frame| {
            matches!(frames::parse_tcp(frame), Some(TcpInfo { dst: d, syn: true, ack: false, .. }) if d == dst)
        })
        .expect("guest sent a SYN");
    frames::quote_of(syn)
}

async fn wait_unreachable(vm: &mut Vm, code: u8) -> Unreachable {
    let found = vm
        .guest
        .run_until(5 * SECOND, |guest| {
            guest
                .received
                .iter()
                .any(|frame| frames::parse_unreachable(frame).is_some_and(|u| u.code == code))
        })
        .await;
    assert!(found, "no ICMP 3/{code}");
    vm.unreachables()
        .into_iter()
        .find(|u| u.code == code)
        .expect("just found")
}

#[tokio::test]
async fn relays_through_the_proxy_and_counts_bytes() {
    let mut vm = vm().await;
    let dst = public(34, 443);
    let handle = vm.guest.open(dst).await;
    vm.guest
        .echo_round_trip(handle, b"hello through the proxy")
        .await;

    assert_eq!(vm.socks.connects(), [dst]);
    let flows = vm.stack.flows();
    assert_eq!(flows.len(), 1);
    let flow = &flows[0];
    assert_eq!(
        (flow.dst, flow.state, flow.link.as_str()),
        (dst, FlowState::Established, "vm")
    );
    assert_eq!(Some(flow.src_port), vm.guest.local_port(handle));
    assert_eq!((flow.bytes_up, flow.bytes_down), (23, 23));
    let stats = vm.stack.stats();
    assert_eq!(
        (stats.bytes_up, stats.bytes_down, stats.flows_active),
        (23, 23, 1)
    );
    assert_eq!(vm.stack.traffic(), Traffic { up: 23, down: 23 });
}

#[tokio::test]
async fn no_syn_ack_until_the_proxy_has_connected() {
    let mut vm = vm().await;
    let dst = public(35, 443);
    let gate = Arc::new(Semaphore::new(0));
    vm.socks
        .script(dst, Script::Gate(Arc::clone(&gate), Box::new(Script::Echo)));

    let handle = vm.guest.connect(dst);
    assert!(vm.until(5 * SECOND, |s| s.connects_to(dst) == 1).await);
    vm.guest.idle(Duration::from_millis(300)).await;
    assert!(
        !syn_ack_from(&vm.guest, dst),
        "SYN-ACK sent before CONNECT succeeded"
    );
    assert_eq!(vm.guest.state(handle), tcp::State::SynSent);
    assert_eq!(vm.stack.flows()[0].state, FlowState::Connecting);

    gate.add_permits(1);
    assert!(vm.guest.wait_state(handle, tcp::State::Established).await);
    assert!(syn_ack_from(&vm.guest, dst));
    vm.guest.echo_round_trip(handle, b"late but fine").await;
}

#[tokio::test]
async fn refused_destination_resets_the_guest() {
    let mut vm = vm().await;
    let dst = public(36, 81);
    vm.socks.script(dst, Script::Fail(5));
    let handle = vm.guest.connect(dst);
    assert!(vm.guest.wait_state(handle, tcp::State::Closed).await);
    assert!(reset_from(&vm.guest, dst));
    assert!(vm.unreachables().is_empty());
    let stats = vm.stack.stats();
    assert_eq!(stats.connect_fail[RejectReason::Refused.index()], 1);
}

#[tokio::test]
async fn proxy_reply_codes_map_to_icmp_with_the_original_header() {
    let cases = [(3, 0), (2, 13), (1, 1), (4, 1), (6, 1)];
    for (rep, code) in cases {
        let mut vm = vm().await;
        let dst = public(37, 443);
        vm.socks.script(dst, Script::Fail(rep));
        vm.guest.connect(dst);
        let unreachable = wait_unreachable(&mut vm, code).await;
        assert_eq!((unreachable.src, unreachable.dst), (GW_IP, GUEST_IP));
        assert_eq!(
            unreachable.quoted,
            guest_syn_quote(&vm.guest, dst),
            "REP {rep}"
        );
        assert!(!syn_ack_from(&vm.guest, dst));
    }
}

#[tokio::test]
async fn connect_reply_timeout_reports_host_unreachable_after_fifteen_seconds() {
    let mut vm = vm().await;
    let dst = public(38, 443);
    vm.socks.script(dst, Script::Hang);
    vm.guest.connect(dst);
    assert!(vm.until(5 * SECOND, |s| s.connects_to(dst) == 1).await);

    // From here on only timers matter, so virtual time is exact.
    tokio::time::pause();
    let start = tokio::time::Instant::now();
    vm.guest.idle(14 * SECOND).await;
    assert!(vm.unreachables().is_empty(), "gave up before 15 s");
    let unreachable = wait_unreachable(&mut vm, 1).await;
    let elapsed = start.elapsed();
    assert!(elapsed <= 15 * SECOND, "ICMP after {elapsed:?}");
    assert_eq!(unreachable.quoted, guest_syn_quote(&vm.guest, dst));
}

#[tokio::test]
async fn blocked_destinations_never_reach_the_proxy() {
    let mut vm = vm().await;
    let mut events = vm.stack.events();
    let blocked = [
        SocketAddrV4::new(Ipv4Addr::new(192, 168, 1, 1), 80),
        SocketAddrV4::new(Ipv4Addr::new(10, 0, 2, 2), 22),
        SocketAddrV4::new(Ipv4Addr::new(127, 0, 0, 1), 8080),
        SocketAddrV4::new(Ipv4Addr::new(169, 254, 169, 254), 80),
        SocketAddrV4::new(Ipv4Addr::new(100, 64, 0, 1), 443),
        public(39, 0),
    ];
    for dst in blocked {
        // smoltcp refuses to dial port 0, so every SYN is built by hand.
        let src = SocketAddrV4::new(GUEST_IP, 50000 + dst.port() % 1000);
        vm.guest
            .send_raw(frames::tcp_syn(GUEST_MAC, GW_MAC, src, dst))
            .await;
    }
    let all_refused = vm
        .guest
        .run_until(5 * SECOND, |guest| {
            guest
                .received
                .iter()
                .filter_map(|frame| frames::parse_unreachable(frame))
                .filter(|u| u.code == 13)
                .count()
                >= blocked.len()
        })
        .await;
    assert!(all_refused);
    assert!(vm.socks.connects().is_empty());
    assert_eq!(vm.socks.accepted(), 0);
    let stats = vm.stack.stats();
    assert_eq!(
        stats.connect_fail[RejectReason::Blocked.index()],
        blocked.len() as u64
    );
    let event = events.try_recv().expect("rejection event");
    assert!(matches!(
        event,
        NetEvent::Rejected {
            proto: Proto::Tcp,
            reason: RejectReason::Blocked,
            ..
        }
    ));
}

#[tokio::test]
async fn closed_gateway_ports_are_reset() {
    let mut vm = vm().await;
    let dst = SocketAddrV4::new(GW_IP, 22);
    let handle = vm.guest.connect(dst);
    assert!(vm.guest.wait_state(handle, tcp::State::Closed).await);
    assert!(reset_from(&vm.guest, dst));
    assert!(vm.socks.connects().is_empty());
}

#[tokio::test]
async fn a_hung_connect_does_not_delay_fifty_others() {
    let mut vm = vm().await;
    let stuck = public(40, 443);
    vm.socks.script(stuck, Script::Hang);
    let stuck_handle = vm.guest.connect(stuck);
    assert!(vm.until(5 * SECOND, |s| s.connects_to(stuck) == 1).await);

    let handles: Vec<_> = (0..50)
        .map(|i| vm.guest.connect(public(41, 1000 + i)))
        .collect();
    let all_up = vm
        .guest
        .run_until(10 * SECOND, |guest| {
            handles
                .iter()
                .all(|&h| guest.state(h) == tcp::State::Established)
        })
        .await;
    assert!(all_up, "the hung CONNECT held up other flows");
    for &handle in &handles {
        vm.guest.echo_round_trip(handle, b"independent").await;
    }
    assert_eq!(vm.guest.state(stuck_handle), tcp::State::SynSent);
}

#[tokio::test]
async fn a_guest_that_stops_reading_stops_upstream_reads() {
    let mut vm = vm().await;
    let dst = public(42, 443);
    let written = Arc::new(AtomicU64::new(0));
    let total = 64 * 1024 * 1024;
    vm.socks
        .script(dst, Script::Source(total, Arc::clone(&written)));
    let handle = vm.guest.connect_with(dst, 16 * 1024);
    assert!(vm.guest.wait_state(handle, tcp::State::Established).await);

    // The guest never reads: wait until the proxy cannot push more.
    let mut last = 0;
    for _ in 0..50 {
        vm.guest.idle(Duration::from_millis(100)).await;
        let now = written.load(Ordering::SeqCst);
        if now == last && now > 0 {
            break;
        }
        last = now;
    }
    let stalled_at = written.load(Ordering::SeqCst);
    assert!(
        stalled_at < 16 * 1024 * 1024,
        "proxy wrote {stalled_at} bytes to a stalled guest"
    );
    vm.guest.idle(Duration::from_millis(300)).await;
    assert_eq!(
        written.load(Ordering::SeqCst),
        stalled_at,
        "upstream kept being read"
    );

    // Reading again resumes the transfer.
    let resumed = vm
        .guest
        .run_until(10 * SECOND, |guest| {
            let socket = guest.tcp(handle);
            let mut sink = [0u8; 8192];
            while socket.can_recv() {
                socket.recv_slice(&mut sink).expect("readable");
            }
            written.load(Ordering::SeqCst) > stalled_at + 1024 * 1024
        })
        .await;
    assert!(resumed);
}

#[tokio::test]
async fn syns_beyond_the_flow_limit_are_reset() {
    let mut vm = vm_with(|config| {
        config.limits = Limits {
            max_flows: 2,
            ..Limits::default()
        };
    })
    .await;
    let first = vm.guest.open(public(43, 1)).await;
    let _second = vm.guest.open(public(43, 2)).await;
    let third = vm.guest.connect(public(43, 3));
    assert!(vm.guest.wait_state(third, tcp::State::Closed).await);
    assert_eq!(vm.socks.connects().len(), 2);
    assert_eq!(
        vm.stack.stats().connect_fail[RejectReason::FlowLimit.index()],
        1
    );

    vm.guest.tcp(first).abort();
    vm.guest.idle(Duration::from_millis(200)).await;
    let fourth = vm.guest.open(public(43, 4)).await;
    vm.guest.echo_round_trip(fourth, b"capacity is back").await;
}

#[tokio::test]
async fn a_guest_reset_cancels_the_pending_connect() {
    let mut vm = vm().await;
    let dst = public(44, 443);
    let gate = Arc::new(Semaphore::new(0));
    vm.socks
        .script(dst, Script::Gate(gate, Box::new(Script::Echo)));
    let handle = vm.guest.connect(dst);
    assert!(vm.until(5 * SECOND, |s| s.connects_to(dst) == 1).await);

    vm.guest.tcp(handle).abort();
    assert!(vm.until(5 * SECOND, |s| s.open_connections() == 0).await);
    assert!(vm.stack.flows().is_empty());
    assert_eq!(vm.stack.stats().flows_active, 0);
}

#[tokio::test]
async fn uploads_arrive_intact_and_are_counted() {
    let mut vm = vm().await;
    let dst = public(45, 443);
    let received = Arc::new(AtomicU64::new(0));
    vm.socks.script(dst, Script::Sink(Arc::clone(&received)));
    let handle = vm.guest.open(dst).await;
    let payload = vec![0xA5u8; 1024 * 1024];
    vm.guest.write_all(handle, &payload).await;
    let total = payload.len() as u64;
    assert!(
        vm.guest
            .run_until(10 * SECOND, |_| received.load(Ordering::SeqCst) == total)
            .await
    );
    assert_eq!(vm.stack.flows()[0].bytes_up, total);
}

#[tokio::test]
async fn idle_connections_outlive_the_socket_timeout() {
    let mut vm = vm().await;
    let handle = vm.guest.open(public(46, 22)).await;
    vm.guest
        .echo_round_trip(handle, b"before a long pause")
        .await;

    // Nothing but timers runs while the connection idles.
    tokio::time::pause();
    vm.guest.idle(300 * SECOND).await;
    tokio::time::resume();

    assert_eq!(vm.guest.state(handle), tcp::State::Established);
    vm.guest.echo_round_trip(handle, b"still there").await;
}

#[tokio::test]
async fn connections_of_a_vanished_guest_are_dropped() {
    let mut vm = vm().await;
    let handle = vm.guest.open(public(47, 22)).await;
    vm.guest.echo_round_trip(handle, b"about to vanish").await;
    assert_eq!(vm.socks.open_connections(), 1);

    // The guest stops answering anything, keep-alive probes included.
    tokio::time::pause();
    tokio::time::sleep(300 * SECOND).await;
    tokio::time::resume();

    assert!(
        vm.socks
            .wait_for(5 * SECOND, |s| s.open_connections() == 0)
            .await
    );
    assert!(vm.stack.flows().is_empty());
}
