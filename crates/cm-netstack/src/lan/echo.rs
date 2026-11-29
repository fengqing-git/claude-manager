//! One ICMP echo from this computer without special privileges.

#[cfg(unix)]
pub(super) use unix::send;
#[cfg(windows)]
pub(super) use windows::send;

#[cfg(unix)]
mod unix {
    use std::io;
    use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
    use std::time::Duration;

    use smoltcp::phy::ChecksumCapabilities;
    use smoltcp::wire::{Icmpv4Packet, Icmpv4Repr};
    use socket2::{Domain, Protocol, Socket, Type};
    use tokio::net::UdpSocket;
    use tokio::time::{Instant, timeout_at};

    /// An unprivileged ICMP datagram socket. macOS hands every incoming ICMP message to
    /// every such socket, IP header included, and leaves our identifier alone, so replies
    /// are matched on source, identifier, sequence number and data.
    pub(crate) async fn send(dst: Ipv4Addr, data: &[u8], wait: Duration) -> io::Result<bool> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4))?;
        socket.set_nonblocking(true)?;
        let socket = UdpSocket::from_std(std::net::UdpSocket::from(socket))?;
        let (ident, seq_no) = request_ids();
        let request = Icmpv4Repr::EchoRequest {
            ident,
            seq_no,
            data,
        };
        let mut packet = vec![0; request.buffer_len()];
        request.emit(
            &mut Icmpv4Packet::new_unchecked(&mut packet),
            &ChecksumCapabilities::default(),
        );
        socket
            .send_to(&packet, SocketAddr::V4(SocketAddrV4::new(dst, 0)))
            .await?;
        let deadline = Instant::now() + wait;
        let mut buf = vec![0; 2048];
        loop {
            let Ok(received) = timeout_at(deadline, socket.recv_from(&mut buf)).await else {
                return Ok(false);
            };
            let (len, from) = received?;
            if from.ip() == std::net::IpAddr::V4(dst) && is_reply(&buf[..len], ident, seq_no, data)
            {
                return Ok(true);
            }
        }
    }

    /// BSD hands the IP header over with its length field rewritten, so the header is
    /// skipped by its own length rather than parsed.
    /// Identifier and sequence number of our own request: random, so replies to other
    /// accounts' or programs' pings on the same host are never taken for ours.
    fn request_ids() -> (u16, u16) {
        use std::collections::hash_map::RandomState;
        use std::hash::BuildHasher;

        let random = RandomState::new().hash_one(std::time::SystemTime::now());
        let [a, b, c, d, ..] = random.to_le_bytes();
        (u16::from_le_bytes([a, b]), u16::from_le_bytes([c, d]))
    }

    fn is_reply(bytes: &[u8], ident: u16, seq_no: u16, data: &[u8]) -> bool {
        let icmp = match bytes.first() {
            Some(first) if first >> 4 == 4 => bytes.get(usize::from(first & 0x0f) * 4..),
            _ => Some(bytes),
        };
        let Some(Ok(packet)) = icmp.map(Icmpv4Packet::new_checked) else {
            return false;
        };
        matches!(
            Icmpv4Repr::parse(&packet, &ChecksumCapabilities::default()),
            Ok(Icmpv4Repr::EchoReply { ident: i, seq_no: s, data: d })
                if i == ident && s == seq_no && d == data
        )
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn reply(ident: u16, seq_no: u16, data: &[u8]) -> Vec<u8> {
            let repr = Icmpv4Repr::EchoReply {
                ident,
                seq_no,
                data,
            };
            let mut packet = vec![0; repr.buffer_len()];
            repr.emit(
                &mut Icmpv4Packet::new_unchecked(&mut packet),
                &ChecksumCapabilities::default(),
            );
            packet
        }

        #[test]
        fn matches_only_our_reply() {
            let ours = reply(7, 9, b"probe");
            assert!(is_reply(&ours, 7, 9, b"probe"));
            assert!(!is_reply(&ours, 8, 9, b"probe"));
            assert!(!is_reply(&ours, 7, 10, b"probe"));
            assert!(!is_reply(&ours, 7, 9, b"other"));
            assert!(!is_reply(&[0; 3], 7, 9, b"probe"));
        }

        #[test]
        fn skips_the_ip_header_macos_includes_whatever_its_length_field_says() {
            let icmp = reply(7, 9, b"probe");
            // ip_len as BSD delivers it: host order, header excluded.
            let mut ip = vec![
                0x45, 0, 13, 0, 0, 0, 0, 0, 64, 1, 0, 0, 192, 168, 9, 1, 10, 0, 0, 2,
            ];
            ip.extend_from_slice(&icmp);
            assert!(is_reply(&ip, 7, 9, b"probe"));
            assert!(!is_reply(&ip[..22], 7, 9, b"probe"));
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod windows {
    use std::io;
    use std::net::Ipv4Addr;
    use std::time::Duration;

    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        ICMP_ECHO_REPLY, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
    };

    const IP_SUCCESS: u32 = 0;
    /// Room for the reply header, our data, an ICMP error and the status block.
    const REPLY_SLACK: usize = 8 + 64;

    /// `IcmpSendEcho` needs no privileges and matches the reply itself; it blocks, so it
    /// runs on the blocking pool.
    pub(crate) async fn send(dst: Ipv4Addr, data: &[u8], wait: Duration) -> io::Result<bool> {
        let data = data.to_vec();
        let timeout = u32::try_from(wait.as_millis()).unwrap_or(u32::MAX);
        tokio::task::spawn_blocking(move || echo(dst, &data, timeout))
            .await
            .map_err(io::Error::other)?
    }

    fn echo(dst: Ipv4Addr, data: &[u8], timeout: u32) -> io::Result<bool> {
        let size = u16::try_from(data.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "echo data too long"))?;
        // SAFETY: no arguments; the handle is closed below.
        let handle = unsafe { IcmpCreateFile() };
        if handle == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let mut reply = vec![0u8; size_of::<ICMP_ECHO_REPLY>() + data.len() + REPLY_SLACK];
        let reply_len = u32::try_from(reply.len()).unwrap_or(u32::MAX);
        // SAFETY: `handle` is open, `data` and `reply` are live buffers of the sizes passed,
        // and no request options are given.
        let replies = unsafe {
            IcmpSendEcho(
                handle,
                u32::from_ne_bytes(dst.octets()),
                data.as_ptr().cast(),
                size,
                std::ptr::null(),
                reply.as_mut_ptr().cast(),
                reply_len,
                timeout,
            )
        };
        // SAFETY: `handle` came from IcmpCreateFile and is closed once.
        unsafe { IcmpCloseHandle(handle) };
        if replies == 0 {
            return Ok(false);
        }
        // SAFETY: on success the buffer starts with an ICMP_ECHO_REPLY; read unaligned
        // because a Vec<u8> carries no alignment guarantee.
        let first = unsafe { reply.as_ptr().cast::<ICMP_ECHO_REPLY>().read_unaligned() };
        Ok(first.Status == IP_SUCCESS && first.Address == u32::from_ne_bytes(dst.octets()))
    }
}
