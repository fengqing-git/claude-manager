//! Test fixtures: a `NetStack` wired to a fake guest over an in-memory link and to
//! a mock SOCKS5 proxy that also plays the DNS resolvers.

pub mod frames;
pub mod guest;
pub mod lan;
pub mod resolver;
pub mod socks;

use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use std::time::Duration;

use cm_netstack::{DnsConfig, FrameLink, LinkHandle, LinkSpec, NetConfig, NetStack};
use hickory_proto::op::{Edns, Message, MessageType, OpCode, Query};
use hickory_proto::rr::{Name, RData, RecordType};
use smoltcp::wire::EthernetAddress;

pub use self::frames::Unreachable;
pub use self::guest::Guest;
pub use self::lan::FakeLan;
pub use self::resolver::MockResolver;
pub use self::socks::{MockSocks, Mode, Script};

pub const GW_MAC: EthernetAddress = EthernetAddress([2, 0, 0, 0, 0, 1]);
pub const GUEST_MAC: EthernetAddress = EthernetAddress([2, 0, 0, 0, 0, 2]);
pub const GW_IP: Ipv4Addr = Ipv4Addr::new(10, 98, 0, 1);
pub const GUEST_IP: Ipv4Addr = Ipv4Addr::new(10, 98, 0, 2);
pub const RESOLVER_1: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(8, 8, 8, 8), 53);
pub const RESOLVER_2: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(1, 1, 1, 1), 53);
pub const SECOND: Duration = Duration::from_secs(1);

/// A public destination; the mock proxy answers for it, nothing real is contacted.
pub fn public(last: u8, port: u16) -> SocketAddrV4 {
    SocketAddrV4::new(Ipv4Addr::new(93, 184, 216, last), port)
}

pub struct Vm {
    pub stack: NetStack,
    pub socks: MockSocks,
    pub resolver: Arc<MockResolver>,
    pub guest: Guest,
    pub link: LinkHandle,
}

pub async fn vm() -> Vm {
    vm_with(|_| {}).await
}

pub async fn vm_with(configure: impl FnOnce(&mut NetConfig)) -> Vm {
    let socks = MockSocks::start(None).await;
    let resolver = MockResolver::new();
    for addr in DnsConfig::default().resolvers {
        socks.script(addr, Script::Dns(Arc::clone(&resolver)));
    }
    let mut config = NetConfig::new(socks.config());
    configure(&mut config);
    let stack = NetStack::new(config);
    let (gateway_side, guest_side) = FrameLink::memory_pair(1500);
    let link = stack
        .attach(LinkSpec::vm("vm", GW_MAC.0), gateway_side)
        .expect("valid link");
    let guest = Guest::new(guest_side, GUEST_MAC, GUEST_IP, GW_IP);
    Vm {
        stack,
        socks,
        resolver,
        guest,
        link,
    }
}

impl Vm {
    /// Keeps the guest running until the proxy satisfies `condition`.
    pub async fn until(&mut self, limit: Duration, condition: impl Fn(&MockSocks) -> bool) -> bool {
        let socks = &self.socks;
        self.guest.run_until(limit, |_| condition(socks)).await
    }

    /// Sends raw UDP from the guest and returns the first reply to `src_port`.
    pub async fn udp_exchange(
        &mut self,
        dst: SocketAddrV4,
        src_port: u16,
        payload: &[u8],
    ) -> Option<Vec<u8>> {
        self.send_udp(dst, src_port, payload).await;
        self.udp_reply(src_port).await.map(|udp| udp.payload)
    }

    pub async fn send_udp(&mut self, dst: SocketAddrV4, src_port: u16, payload: &[u8]) {
        let src = SocketAddrV4::new(GUEST_IP, src_port);
        self.guest
            .send_raw(frames::udp(GUEST_MAC, GW_MAC, src, dst, payload))
            .await;
    }

    /// Runs the guest until a datagram for `port` arrives.
    pub async fn udp_reply(&mut self, port: u16) -> Option<frames::UdpInfo> {
        let find = |guest: &Guest| {
            guest
                .received
                .iter()
                .filter_map(|frame| frames::parse_udp(frame))
                .find(|udp| udp.dst.port() == port)
        };
        self.guest
            .run_until(5 * SECOND, |guest| find(guest).is_some())
            .await;
        find(&self.guest)
    }

    pub async fn dns(&mut self, query: &[u8], src_port: u16) -> Message {
        self.send_udp(SocketAddrV4::new(GW_IP, 53), src_port, query)
            .await;
        self.dns_reply(src_port).await
    }

    pub async fn dns_reply(&mut self, port: u16) -> Message {
        let reply = self.udp_reply(port).await.expect("DNS reply");
        Message::from_vec(&reply.payload).expect("valid DNS reply")
    }

    pub fn unreachables(&self) -> Vec<Unreachable> {
        self.guest
            .received
            .iter()
            .filter_map(|frame| frames::parse_unreachable(frame))
            .collect()
    }
}

/// Moves virtual time forward by `by` while nothing but timers can make progress.
pub async fn skip(by: Duration) {
    // What has just been woken gets to set its timers first.
    tokio::time::sleep(Duration::from_millis(20)).await;
    tokio::time::pause();
    tokio::time::advance(by).await;
    tokio::time::resume();
}

/// The IPv4 addresses a DNS message answers with.
pub fn addresses(message: &Message) -> Vec<Ipv4Addr> {
    message
        .answers
        .iter()
        .filter_map(|record| match record.data {
            RData::A(a) => Some(a.0),
            _ => None,
        })
        .collect()
}

pub fn dns_query(id: u16, name: &str, qtype: RecordType, edns: bool) -> Vec<u8> {
    let mut message = Message::new(id, MessageType::Query, OpCode::Query);
    message.metadata.recursion_desired = true;
    message.add_query(Query::query(
        Name::from_ascii(name).expect("valid name"),
        qtype,
    ));
    if edns {
        let mut opt = Edns::new();
        opt.set_max_payload(1232);
        message.set_edns(opt);
    }
    message.to_vec().expect("encodable query")
}
