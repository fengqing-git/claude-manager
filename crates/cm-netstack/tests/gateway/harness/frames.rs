//! Hand-built guest frames and parsers for what the gateway sends back.

use std::net::{Ipv4Addr, SocketAddrV4};

use bytes::BytesMut;
use cm_netstack::Frame;
use smoltcp::phy::ChecksumCapabilities;
use smoltcp::wire::{
    ArpOperation, ArpPacket, ArpRepr, EthernetAddress, EthernetFrame, EthernetProtocol,
    EthernetRepr, Icmpv4Message, Icmpv4Packet, Icmpv4Repr, IpProtocol, Ipv4Packet, Ipv4Repr,
    TcpControl, TcpPacket, TcpRepr, TcpSeqNumber, UdpPacket, UdpRepr,
};

pub fn ethernet(
    src: EthernetAddress,
    dst: EthernetAddress,
    ethertype: EthernetProtocol,
    payload_len: usize,
    fill: impl FnOnce(&mut [u8]),
) -> Frame {
    let mut buffer = BytesMut::zeroed(EthernetFrame::<&[u8]>::buffer_len(payload_len));
    let mut frame = EthernetFrame::new_unchecked(&mut buffer[..]);
    EthernetRepr {
        src_addr: src,
        dst_addr: dst,
        ethertype,
    }
    .emit(&mut frame);
    fill(frame.payload_mut());
    buffer.freeze()
}

fn ipv4(
    src_mac: EthernetAddress,
    dst_mac: EthernetAddress,
    repr: Ipv4Repr,
    fill: impl FnOnce(&mut [u8]),
) -> Frame {
    let len = repr.buffer_len() + repr.payload_len;
    ethernet(src_mac, dst_mac, EthernetProtocol::Ipv4, len, |buffer| {
        let mut packet = Ipv4Packet::new_unchecked(buffer);
        repr.emit(&mut packet, &ChecksumCapabilities::default());
        fill(packet.payload_mut());
    })
}

pub fn udp(
    src_mac: EthernetAddress,
    dst_mac: EthernetAddress,
    src: SocketAddrV4,
    dst: SocketAddrV4,
    payload: &[u8],
) -> Frame {
    let repr = Ipv4Repr {
        src_addr: *src.ip(),
        dst_addr: *dst.ip(),
        next_header: IpProtocol::Udp,
        payload_len: 8 + payload.len(),
        hop_limit: 64,
    };
    ipv4(src_mac, dst_mac, repr, |buffer| {
        UdpRepr {
            src_port: src.port(),
            dst_port: dst.port(),
        }
        .emit(
            &mut UdpPacket::new_unchecked(buffer),
            &(*src.ip()).into(),
            &(*dst.ip()).into(),
            payload.len(),
            |out| out.copy_from_slice(payload),
            &ChecksumCapabilities::default(),
        );
    })
}

pub fn raw_ipv4(
    src_mac: EthernetAddress,
    dst_mac: EthernetAddress,
    src: Ipv4Addr,
    dst: Ipv4Addr,
    protocol: u8,
    payload: &[u8],
) -> Frame {
    let repr = Ipv4Repr {
        src_addr: src,
        dst_addr: dst,
        next_header: IpProtocol::from(protocol),
        payload_len: payload.len(),
        hop_limit: 64,
    };
    ipv4(src_mac, dst_mac, repr, |buffer| {
        buffer.copy_from_slice(payload)
    })
}

pub fn echo_request(
    src_mac: EthernetAddress,
    dst_mac: EthernetAddress,
    src: Ipv4Addr,
    dst: Ipv4Addr,
) -> Frame {
    let icmp = Icmpv4Repr::EchoRequest {
        ident: 0x1234,
        seq_no: 1,
        data: b"ping",
    };
    let repr = Ipv4Repr {
        src_addr: src,
        dst_addr: dst,
        next_header: IpProtocol::Icmp,
        payload_len: icmp.buffer_len(),
        hop_limit: 64,
    };
    ipv4(src_mac, dst_mac, repr, |buffer| {
        icmp.emit(
            &mut Icmpv4Packet::new_unchecked(buffer),
            &ChecksumCapabilities::default(),
        );
    })
}

pub fn tcp_syn(
    src_mac: EthernetAddress,
    dst_mac: EthernetAddress,
    src: SocketAddrV4,
    dst: SocketAddrV4,
) -> Frame {
    let repr = TcpRepr {
        src_port: src.port(),
        dst_port: dst.port(),
        control: TcpControl::Syn,
        seq_number: TcpSeqNumber(0x1000),
        ack_number: None,
        window_len: 64240,
        window_scale: None,
        max_seg_size: Some(1460),
        sack_permitted: false,
        sack_ranges: [None; 3],
        timestamp: None,
        payload: &[],
    };
    let ip = Ipv4Repr {
        src_addr: *src.ip(),
        dst_addr: *dst.ip(),
        next_header: IpProtocol::Tcp,
        payload_len: repr.buffer_len(),
        hop_limit: 64,
    };
    ipv4(src_mac, dst_mac, ip, |buffer| {
        repr.emit(
            &mut TcpPacket::new_unchecked(buffer),
            &(*src.ip()).into(),
            &(*dst.ip()).into(),
            &ChecksumCapabilities::default(),
        );
    })
}

pub fn arp_request(sender_mac: EthernetAddress, sender_ip: Ipv4Addr, target_ip: Ipv4Addr) -> Frame {
    let repr = ArpRepr::EthernetIpv4 {
        operation: ArpOperation::Request,
        source_hardware_addr: sender_mac,
        source_protocol_addr: sender_ip,
        target_hardware_addr: EthernetAddress([0; 6]),
        target_protocol_addr: target_ip,
    };
    ethernet(
        sender_mac,
        EthernetAddress::BROADCAST,
        EthernetProtocol::Arp,
        repr.buffer_len(),
        |buffer| repr.emit(&mut ArpPacket::new_unchecked(buffer)),
    )
}

pub fn ipv6(src_mac: EthernetAddress, dst_mac: EthernetAddress) -> Frame {
    ethernet(src_mac, dst_mac, EthernetProtocol::Ipv6, 40, |buffer| {
        buffer[0] = 0x60
    })
}

fn ip_packet(frame: &[u8]) -> Option<Ipv4Packet<&[u8]>> {
    let ethernet = EthernetFrame::new_checked(frame).ok()?;
    if ethernet.ethertype() != EthernetProtocol::Ipv4 {
        return None;
    }
    let packet = Ipv4Packet::new_checked(&frame[14..]).ok()?;
    packet.verify_checksum().then_some(packet)
}

pub struct UdpInfo {
    pub src: SocketAddrV4,
    pub dst: SocketAddrV4,
    pub payload: Vec<u8>,
}

pub fn parse_udp(frame: &[u8]) -> Option<UdpInfo> {
    let packet = ip_packet(frame)?;
    if packet.next_header() != IpProtocol::Udp {
        return None;
    }
    let datagram = UdpPacket::new_checked(packet.payload()).ok()?;
    assert!(
        datagram.verify_checksum(&packet.src_addr().into(), &packet.dst_addr().into()),
        "gateway sent a UDP datagram with a bad checksum"
    );
    Some(UdpInfo {
        src: SocketAddrV4::new(packet.src_addr(), datagram.src_port()),
        dst: SocketAddrV4::new(packet.dst_addr(), datagram.dst_port()),
        payload: datagram.payload().to_vec(),
    })
}

pub struct Unreachable {
    pub src: Ipv4Addr,
    pub dst: Ipv4Addr,
    pub code: u8,
    pub quoted: Vec<u8>,
}

pub fn parse_unreachable(frame: &[u8]) -> Option<Unreachable> {
    let packet = ip_packet(frame)?;
    if packet.next_header() != IpProtocol::Icmp {
        return None;
    }
    let icmp = Icmpv4Packet::new_checked(packet.payload()).ok()?;
    assert!(
        icmp.verify_checksum(),
        "gateway sent ICMP with a bad checksum"
    );
    if icmp.msg_type() != Icmpv4Message::DstUnreachable {
        return None;
    }
    Some(Unreachable {
        src: packet.src_addr(),
        dst: packet.dst_addr(),
        code: icmp.msg_code(),
        quoted: icmp.data().to_vec(),
    })
}

pub fn parse_ipv4_src(frame: &[u8]) -> Option<Ipv4Addr> {
    ip_packet(frame).map(|packet| packet.src_addr())
}

pub fn is_echo_reply(frame: &[u8]) -> bool {
    ip_packet(frame)
        .filter(|packet| packet.next_header() == IpProtocol::Icmp)
        .and_then(|packet| {
            Icmpv4Packet::new_checked(packet.payload())
                .ok()
                .map(|icmp| icmp.msg_type())
        })
        == Some(Icmpv4Message::EchoReply)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TcpInfo {
    pub src: SocketAddrV4,
    pub dst: SocketAddrV4,
    pub syn: bool,
    pub ack: bool,
    pub rst: bool,
}

pub fn parse_tcp(frame: &[u8]) -> Option<TcpInfo> {
    let packet = ip_packet(frame)?;
    if packet.next_header() != IpProtocol::Tcp {
        return None;
    }
    let segment = TcpPacket::new_checked(packet.payload()).ok()?;
    Some(TcpInfo {
        src: SocketAddrV4::new(packet.src_addr(), segment.src_port()),
        dst: SocketAddrV4::new(packet.dst_addr(), segment.dst_port()),
        syn: segment.syn(),
        ack: segment.ack(),
        rst: segment.rst(),
    })
}

/// The IP header and first 8 TCP bytes of a frame, as an ICMP error would quote them.
pub fn quote_of(frame: &[u8]) -> Vec<u8> {
    let packet = ip_packet(frame).expect("an IPv4 frame");
    let len = usize::from(packet.header_len()) + 8;
    frame[14..14 + len].to_vec()
}

pub fn parse_arp_reply(frame: &[u8]) -> Option<(EthernetAddress, Ipv4Addr, Ipv4Addr)> {
    let ethernet = EthernetFrame::new_checked(frame).ok()?;
    if ethernet.ethertype() != EthernetProtocol::Arp {
        return None;
    }
    match ArpRepr::parse(&ArpPacket::new_checked(&frame[14..]).ok()?).ok()? {
        ArpRepr::EthernetIpv4 {
            operation: ArpOperation::Reply,
            source_hardware_addr,
            source_protocol_addr,
            target_protocol_addr,
            ..
        } => Some((
            source_hardware_addr,
            source_protocol_addr,
            target_protocol_addr,
        )),
        _ => None,
    }
}
