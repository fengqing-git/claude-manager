//! Destinations the guest may never reach through the proxy, and the private ones it may
//! reach directly when the account allows LAN access.

use std::net::{Ipv4Addr, SocketAddrV4};

/// Private, shared, loopback, link-local, documentation, benchmarking, multicast and
/// reserved space (RFC 6890). Gateway services are matched before this table is consulted.
const BLOCKED: &[(Ipv4Addr, u8)] = &[
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    (Ipv4Addr::new(127, 0, 0, 0), 8),
    (Ipv4Addr::new(169, 254, 0, 0), 16),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(192, 0, 0, 0), 24),
    (Ipv4Addr::new(192, 0, 2, 0), 24),
    (Ipv4Addr::new(192, 88, 99, 0), 24),
    (Ipv4Addr::new(192, 168, 0, 0), 16),
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    (Ipv4Addr::new(198, 51, 100, 0), 24),
    (Ipv4Addr::new(203, 0, 113, 0), 24),
    (Ipv4Addr::new(224, 0, 0, 0), 4),
    (Ipv4Addr::new(240, 0, 0, 0), 4),
];

/// Private networks (RFC 1918) and shared address space (RFC 6598: Tailscale and other
/// overlays), which accounts that allow LAN access reach directly from this computer.
/// Every one of them is also in [`BLOCKED`]; loopback, link-local and the rest never open.
const LAN: &[(Ipv4Addr, u8)] = &[
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(192, 168, 0, 0), 16),
];

pub(crate) fn is_blocked_ip(ip: Ipv4Addr) -> bool {
    contains(BLOCKED, ip)
}

pub(crate) fn is_lan_ip(ip: Ipv4Addr) -> bool {
    contains(LAN, ip)
}

fn contains(table: &[(Ipv4Addr, u8)], ip: Ipv4Addr) -> bool {
    let ip = u32::from(ip);
    table
        .iter()
        .any(|&(network, prefix)| ip & mask(prefix) == u32::from(network))
}

pub(crate) fn is_blocked_tcp(dst: SocketAddrV4) -> bool {
    dst.port() == 0 || is_blocked_ip(*dst.ip())
}

fn mask(prefix: u8) -> u32 {
    u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().expect("valid test address")
    }

    #[test]
    fn table_entries_are_canonical_networks() {
        for &(network, prefix) in BLOCKED.iter().chain(LAN) {
            assert_eq!(u32::from(network) & !mask(prefix), 0, "{network}/{prefix}");
        }
    }

    #[test]
    fn lan_covers_private_and_shared_space_at_both_edges() {
        let edges = [
            ("10.0.0.0", "10.255.255.255"),
            ("100.64.0.0", "100.127.255.255"),
            ("172.16.0.0", "172.31.255.255"),
            ("192.168.0.0", "192.168.255.255"),
        ];
        for (first, last) in edges {
            for edge in [first, last] {
                assert!(is_lan_ip(ip(edge)), "{edge}");
                assert!(
                    is_blocked_ip(ip(edge)),
                    "{edge} is blocked unless LAN access is on"
                );
            }
        }
    }

    #[test]
    fn lan_never_includes_loopback_link_local_or_reserved_space() {
        for outside in [
            "0.0.0.0",
            "1.1.1.1",
            "9.255.255.255",
            "11.0.0.0",
            "100.63.255.255",
            "100.128.0.0",
            "127.0.0.1",
            "169.254.169.254",
            "172.15.255.255",
            "172.32.0.0",
            "192.0.0.1",
            "192.0.2.1",
            "192.167.255.255",
            "192.169.0.0",
            "198.18.0.1",
            "203.0.113.1",
            "224.0.0.251",
            "239.255.255.250",
            "255.255.255.255",
        ] {
            assert!(!is_lan_ip(ip(outside)), "{outside}");
        }
    }

    #[test]
    fn blocks_every_reserved_range_at_both_edges() {
        let edges = [
            ("0.0.0.0", "0.255.255.255"),
            ("10.0.0.0", "10.255.255.255"),
            ("100.64.0.0", "100.127.255.255"),
            ("127.0.0.0", "127.255.255.255"),
            ("169.254.0.0", "169.254.255.255"),
            ("172.16.0.0", "172.31.255.255"),
            ("192.0.0.0", "192.0.0.255"),
            ("192.0.2.0", "192.0.2.255"),
            ("192.88.99.0", "192.88.99.255"),
            ("192.168.0.0", "192.168.255.255"),
            ("198.18.0.0", "198.19.255.255"),
            ("198.51.100.0", "198.51.100.255"),
            ("203.0.113.0", "203.0.113.255"),
            ("224.0.0.0", "239.255.255.255"),
            ("240.0.0.0", "255.255.255.255"),
        ];
        for (first, last) in edges {
            assert!(is_blocked_ip(ip(first)), "{first}");
            assert!(is_blocked_ip(ip(last)), "{last}");
        }
    }

    #[test]
    fn allows_public_addresses_next_to_blocked_ranges() {
        for allowed in [
            "1.1.1.1",
            "8.8.8.8",
            "9.255.255.255",
            "11.0.0.0",
            "100.63.255.255",
            "100.128.0.0",
            "126.255.255.255",
            "128.0.0.0",
            "169.253.255.255",
            "172.15.255.255",
            "172.32.0.0",
            "192.0.1.0",
            "192.167.255.255",
            "192.169.0.0",
            "198.17.255.255",
            "198.20.0.0",
            "223.255.255.255",
        ] {
            assert!(!is_blocked_ip(ip(allowed)), "{allowed}");
        }
    }

    #[test]
    fn tcp_port_zero_is_blocked_even_for_public_hosts() {
        assert!(is_blocked_tcp(SocketAddrV4::new(ip("1.1.1.1"), 0)));
        assert!(!is_blocked_tcp(SocketAddrV4::new(ip("1.1.1.1"), 443)));
        assert!(is_blocked_tcp(SocketAddrV4::new(ip("10.0.2.2"), 22)));
    }
}
