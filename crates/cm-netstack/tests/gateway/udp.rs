use std::net::{Ipv4Addr, SocketAddrV4};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use cm_netstack::{NetEvent, Proto, RejectReason};
use smoltcp::wire::EthernetAddress;

use crate::harness::frames;
use crate::harness::*;

fn sntp_request(transmit: [u8; 8]) -> [u8; 48] {
    let mut request = [0u8; 48];
    request[0] = (4 << 3) | 3;
    request[40..48].copy_from_slice(&transmit);
    request
}

#[tokio::test]
async fn non_dns_udp_gets_port_unreachable() {
    let mut vm = vm().await;
    let mut events = vm.stack.events();
    let dst = SocketAddrV4::new(Ipv4Addr::new(1, 1, 1, 1), 443);
    let datagram = frames::udp(
        GUEST_MAC,
        GW_MAC,
        SocketAddrV4::new(GUEST_IP, 5555),
        dst,
        b"quic",
    );
    vm.guest.send_raw(datagram.clone()).await;
    assert!(
        vm.guest
            .run_until(5 * SECOND, |guest| !guest.received.is_empty())
            .await
    );
    let unreachable = frames::parse_unreachable(&vm.guest.received[0]).expect("ICMP");
    assert_eq!((unreachable.code, unreachable.src), (3, GW_IP));
    assert_eq!(unreachable.quoted, &datagram[14..14 + 28]);
    assert_eq!(vm.stack.stats().udp_blocked, 1);
    assert_eq!(
        events.try_recv().ok(),
        Some(NetEvent::Rejected {
            link: "vm".into(),
            dst,
            proto: Proto::Udp,
            reason: RejectReason::Blocked,
        })
    );
    assert!(vm.socks.connects().is_empty());
}

#[tokio::test]
async fn port_unreachable_errors_are_rate_limited() {
    let mut vm = vm().await;
    // Only timers and in-memory channels from here on: virtual time is exact.
    tokio::time::pause();
    let src = SocketAddrV4::new(GUEST_IP, 6000);
    let dst = SocketAddrV4::new(Ipv4Addr::new(1, 1, 1, 1), 9);
    for _ in 0..300 {
        vm.guest
            .send_raw(frames::udp(GUEST_MAC, GW_MAC, src, dst, b"x"))
            .await;
    }
    vm.guest.idle(Duration::from_millis(1)).await;
    assert_eq!(vm.unreachables().len(), 200, "burst");
    assert_eq!(vm.stack.stats().udp_blocked, 300);

    vm.guest.received.clear();
    tokio::time::advance(SECOND).await;
    for _ in 0..300 {
        vm.guest
            .send_raw(frames::udp(GUEST_MAC, GW_MAC, src, dst, b"x"))
            .await;
    }
    vm.guest.idle(Duration::from_millis(1)).await;
    assert_eq!(vm.unreachables().len(), 100, "refill rate");
}

#[tokio::test]
async fn sntp_is_answered_from_the_host_clock() {
    let mut vm = vm().await;
    let reply = vm
        .udp_exchange(SocketAddrV4::new(GW_IP, 123), 7000, &sntp_request([7; 8]))
        .await
        .expect("SNTP reply");
    assert_eq!(reply.len(), 48);
    assert_eq!(reply[0], (4 << 3) | 4, "LI 0, VN 4, server mode");
    assert_eq!(reply[1], 3, "stratum");
    assert_eq!(&reply[12..16], &GW_IP.octets(), "reference ID");
    assert_eq!(&reply[24..32], &[7; 8], "originate");
    let seconds = u64::from(u32::from_be_bytes(
        reply[40..44].try_into().expect("4 bytes"),
    ));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("after 1970")
        .as_secs()
        + 2_208_988_800;
    assert!(
        seconds.abs_diff(now) <= 5,
        "server time {seconds}, host {now}"
    );
}

#[tokio::test]
async fn ntp_to_other_hosts_is_refused() {
    let mut vm = vm().await;
    let pool = SocketAddrV4::new(Ipv4Addr::new(162, 159, 200, 1), 123);
    let datagram = frames::udp(
        GUEST_MAC,
        GW_MAC,
        SocketAddrV4::new(GUEST_IP, 7001),
        pool,
        &sntp_request([1; 8]),
    );
    vm.guest.send_raw(datagram).await;
    assert!(
        vm.guest
            .run_until(5 * SECOND, |guest| !guest.received.is_empty())
            .await
    );
    assert_eq!(vm.unreachables()[0].code, 3);
}

#[tokio::test]
async fn broadcast_and_multicast_udp_is_dropped_silently() {
    let mut vm = vm().await;
    let src = SocketAddrV4::new(GUEST_IP, 137);
    let targets = [
        (
            SocketAddrV4::new(Ipv4Addr::new(10, 98, 0, 255), 137),
            EthernetAddress::BROADCAST,
        ),
        (
            SocketAddrV4::new(Ipv4Addr::BROADCAST, 68),
            EthernetAddress::BROADCAST,
        ),
        (
            SocketAddrV4::new(Ipv4Addr::new(224, 0, 0, 251), 5353),
            EthernetAddress([0x01, 0x00, 0x5e, 0, 0, 0xfb]),
        ),
    ];
    for (dst, mac) in targets {
        vm.guest
            .send_raw(frames::udp(GUEST_MAC, mac, src, dst, b"x"))
            .await;
    }
    vm.guest.idle(Duration::from_millis(200)).await;
    assert!(vm.guest.received.is_empty());
    assert_eq!(vm.stack.stats().udp_blocked, 3);
}
