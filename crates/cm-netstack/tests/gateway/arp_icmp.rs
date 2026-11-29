use std::net::Ipv4Addr;
use std::time::Duration;

use bytes::Bytes;
use smoltcp::wire::{EthernetAddress, EthernetProtocol};

use crate::harness::frames;
use crate::harness::*;

#[tokio::test]
async fn answers_arp_for_the_gateway_but_not_for_probes() {
    let mut vm = vm().await;
    vm.guest
        .send_raw(frames::arp_request(GUEST_MAC, GUEST_IP, GW_IP))
        .await;
    assert!(
        vm.guest
            .run_until(5 * SECOND, |guest| !guest.received.is_empty())
            .await
    );
    let reply = frames::parse_arp_reply(&vm.guest.received[0]).expect("ARP reply");
    assert_eq!(reply, (GW_MAC, GW_IP, GUEST_IP));

    vm.guest.received.clear();
    let probes = [
        // Duplicate address detection: sender 0.0.0.0.
        frames::arp_request(GUEST_MAC, Ipv4Addr::UNSPECIFIED, GUEST_IP),
        frames::arp_request(GUEST_MAC, Ipv4Addr::UNSPECIFIED, GW_IP),
        // Gratuitous announcement.
        frames::arp_request(GUEST_MAC, GUEST_IP, GUEST_IP),
        // Another host on the subnet.
        frames::arp_request(GUEST_MAC, GUEST_IP, Ipv4Addr::new(10, 98, 0, 7)),
    ];
    for probe in probes {
        vm.guest.send_raw(probe).await;
    }
    vm.guest.idle(Duration::from_millis(200)).await;
    assert!(vm.guest.received.is_empty(), "answered an ARP probe");
}

#[tokio::test]
async fn answers_pings_to_the_gateway_only() {
    let mut vm = vm().await;
    vm.guest
        .send_raw(frames::echo_request(GUEST_MAC, GW_MAC, GUEST_IP, GW_IP))
        .await;
    assert!(
        vm.guest
            .run_until(5 * SECOND, |guest| guest
                .received
                .iter()
                .any(|f| frames::is_echo_reply(f)))
            .await
    );
    vm.guest.received.clear();
    vm.guest
        .send_raw(frames::echo_request(
            GUEST_MAC,
            GW_MAC,
            GUEST_IP,
            Ipv4Addr::new(1, 1, 1, 1),
        ))
        .await;
    vm.guest.idle(Duration::from_millis(200)).await;
    assert!(vm.guest.received.is_empty(), "pinged the internet");
    assert!(vm.socks.connects().is_empty());
}

#[tokio::test]
async fn drops_and_counts_ipv6() {
    let mut vm = vm().await;
    vm.guest.send_raw(frames::ipv6(GUEST_MAC, GW_MAC)).await;
    vm.guest
        .send_raw(frames::ipv6(
            GUEST_MAC,
            EthernetAddress([0x33, 0x33, 0, 0, 0, 1]),
        ))
        .await;
    vm.guest.idle(Duration::from_millis(200)).await;
    assert!(vm.guest.received.is_empty());
    assert_eq!(vm.stack.stats().ipv6_dropped, 2);
}

#[tokio::test]
async fn drops_oversized_and_foreign_frames() {
    let mut vm = vm().await;
    vm.guest.send_raw(Bytes::from(vec![0u8; 1515])).await;
    let foreign = frames::ethernet(
        GUEST_MAC,
        GW_MAC,
        EthernetProtocol::Unknown(0x88B5),
        46,
        |_| {},
    );
    vm.guest.send_raw(foreign).await;
    vm.guest.idle(Duration::from_millis(200)).await;
    let stats = vm.stack.stats();
    assert_eq!((stats.rx_truncated, stats.other_dropped), (1, 1));
    assert!(vm.guest.received.is_empty());
}

#[tokio::test]
async fn other_protocols_get_protocol_unreachable() {
    let mut vm = vm().await;
    let gre = frames::raw_ipv4(
        GUEST_MAC,
        GW_MAC,
        GUEST_IP,
        Ipv4Addr::new(1, 1, 1, 1),
        47,
        &[0; 16],
    );
    vm.guest.send_raw(gre).await;
    assert!(
        vm.guest
            .run_until(5 * SECOND, |guest| !guest.received.is_empty())
            .await
    );
    assert_eq!(vm.unreachables()[0].code, 2);
}

/// Deterministic pseudo-random bytes, so a failure can be replayed.
struct Noise(u64);

impl Noise {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

#[tokio::test]
async fn survives_garbage_frames() {
    let mut vm = vm().await;
    let mut noise = Noise(0x5EED);
    let seeds = [
        frames::tcp_syn(
            GUEST_MAC,
            GW_MAC,
            std::net::SocketAddrV4::new(GUEST_IP, 41000),
            public(110, 443),
        ),
        frames::udp(
            GUEST_MAC,
            GW_MAC,
            std::net::SocketAddrV4::new(GUEST_IP, 41001),
            std::net::SocketAddrV4::new(GW_IP, 53),
            &dns_query(1, "example.com.", hickory_proto::rr::RecordType::A, true),
        ),
        frames::arp_request(GUEST_MAC, GUEST_IP, GW_IP),
        frames::echo_request(GUEST_MAC, GW_MAC, GUEST_IP, GW_IP),
    ];
    for round in 0..2000 {
        let mut frame = seeds[round % seeds.len()].to_vec();
        for _ in 0..1 + noise.next() % 4 {
            let index = (noise.next() as usize) % frame.len();
            frame[index] = noise.next() as u8;
        }
        if noise.next().is_multiple_of(8) {
            frame.truncate((noise.next() as usize) % frame.len());
        }
        vm.guest.send_raw(Bytes::from(frame)).await;
    }
    vm.guest.idle(Duration::from_millis(300)).await;
    // The fake guest's own stack answers some replies, so a few more frames arrive.
    assert!(vm.stack.stats().frames_in >= 2000);

    let handle = vm.guest.open(public(111, 443)).await;
    vm.guest.echo_round_trip(handle, b"still standing").await;
}
