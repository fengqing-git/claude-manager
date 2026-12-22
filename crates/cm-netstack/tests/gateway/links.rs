//! The datagram transport used for VM NICs, over a real socket pair.

use cm_netstack::{FrameLink, LinkSpec, NetConfig, NetStack};

use crate::harness::*;

#[cfg(unix)]
#[tokio::test]
async fn tcp_works_over_a_datagram_socket_pair() {
    use std::os::fd::OwnedFd;
    use std::os::unix::net::UnixDatagram;

    let socks = MockSocks::start(None).await;
    let stack = NetStack::new(NetConfig::new(socks.config()));
    let (ours, theirs) = UnixDatagram::pair().expect("socket pair");
    let gateway_side = FrameLink::unix_datagram(OwnedFd::from(ours), 1500).expect("datagram link");
    let guest_side = FrameLink::unix_datagram(OwnedFd::from(theirs), 1500).expect("datagram link");
    let _link = stack
        .attach(LinkSpec::vm("vm", GW_MAC.0), gateway_side)
        .expect("valid link");
    let mut guest = Guest::new(guest_side, GUEST_MAC, GUEST_IP, GW_IP);

    let handle = guest.open(public(90, 443)).await;
    let payload: Vec<u8> = (0..200_000u32).map(|i| (i % 251) as u8).collect();
    guest.echo_round_trip(handle, &payload).await;
    let stats = stack.stats();
    assert!(stats.frames_in > 100 && stats.frames_out > 100);
    assert_eq!(stats.rx_truncated, 0);
}

#[tokio::test]
async fn link_and_spec_must_agree_on_the_mtu() {
    let socks = MockSocks::start(None).await;
    let stack = NetStack::new(NetConfig::new(socks.config()));
    let (gateway_side, _) = FrameLink::memory_pair(9000);
    let result = stack.attach(LinkSpec::vm("vm", GW_MAC.0), gateway_side);
    assert!(result.is_err());
}
