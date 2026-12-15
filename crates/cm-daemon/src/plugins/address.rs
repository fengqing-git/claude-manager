//! Which addresses a plugin's requests may reach directly: public ones only, so that a name a
//! plugin declares cannot be pointed at this computer or its network.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use thiserror::Error;

/// A declared name resolved to an address that is not public.
#[derive(Debug, Error)]
#[error("the name resolves to an address that is not public")]
pub(crate) struct NotPublic;

/// Where proxy programs that answer names themselves put their stand-in addresses.
const PLACEHOLDERS: (Ipv4Addr, u8) = (Ipv4Addr::new(198, 18, 0, 0), 15);

/// Blocks of IPv4 that are not the public internet.
const NOT_PUBLIC_V4: &[(Ipv4Addr, u8)] = &[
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
    PLACEHOLDERS,
    (Ipv4Addr::new(198, 51, 100, 0), 24),
    (Ipv4Addr::new(203, 0, 113, 0), 24),
    (Ipv4Addr::new(224, 0, 0, 0), 4),
    (Ipv4Addr::new(240, 0, 0, 0), 4),
];

fn in_v4(address: Ipv4Addr, (block, bits): (Ipv4Addr, u8)) -> bool {
    let mask = u32::MAX.checked_shl(32 - u32::from(bits)).unwrap_or(0);
    u32::from(address) & mask == u32::from(block) & mask
}

fn in_v6(address: Ipv6Addr, block: Ipv6Addr, bits: u8) -> bool {
    let mask = u128::MAX.checked_shl(128 - u32::from(bits)).unwrap_or(0);
    u128::from(address) & mask == u128::from(block) & mask
}

/// The IPv4 address an IPv6 one carries and is reached through, if any.
fn embedded_v4(address: Ipv6Addr) -> Option<Ipv4Addr> {
    let bits = u128::from(address);
    let low = Ipv4Addr::from(bits as u32);
    if let Some(mapped) = address.to_ipv4_mapped() {
        return Some(mapped);
    }
    // IPv4-compatible (::a.b.c.d) and NAT64 (64:ff9b::a.b.c.d).
    if bits >> 32 == 0 || in_v6(address, Ipv6Addr::new(0x64, 0xff9b, 0, 0, 0, 0, 0, 0), 96) {
        return Some(low);
    }
    // 6to4 (2002:a.b.c.d::/48).
    if in_v6(address, Ipv6Addr::new(0x2002, 0, 0, 0, 0, 0, 0, 0), 16) {
        return Some(Ipv4Addr::from((bits >> 80) as u32));
    }
    None
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    !NOT_PUBLIC_V4.iter().any(|block| in_v4(address, *block))
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    if let Some(v4) = embedded_v4(address) {
        return is_public_v4(v4);
    }
    // Global unicast only, without documentation, IETF protocol assignments (Teredo, ORCHID,
    // benchmarking) and the newer documentation block.
    in_v6(address, Ipv6Addr::new(0x2000, 0, 0, 0, 0, 0, 0, 0), 3)
        && !in_v6(address, Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 0), 32)
        && !in_v6(address, Ipv6Addr::new(0x2001, 0, 0, 0, 0, 0, 0, 0), 23)
        && !in_v6(address, Ipv6Addr::new(0x3fff, 0, 0, 0, 0, 0, 0, 0), 20)
}

pub(crate) fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => is_public_v6(v6),
    }
}

fn is_placeholder(address: IpAddr) -> bool {
    let v4 = match address {
        IpAddr::V4(v4) => Some(v4),
        IpAddr::V6(v6) => v6.to_ipv4_mapped(),
    };
    v4.is_some_and(|v4| in_v4(v4, PLACEHOLDERS))
}

/// Whether a declared name that resolved to `addresses` may be reached at them: all of them
/// public, or all of them stand-ins of a proxy program.
pub(crate) fn check(addresses: &[IpAddr]) -> Result<(), NotPublic> {
    if addresses.iter().all(|address| is_public(*address))
        || (!addresses.is_empty() && addresses.iter().all(|address| is_placeholder(*address)))
    {
        Ok(())
    } else {
        Err(NotPublic)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(text: &str) -> IpAddr {
        text.parse().unwrap()
    }

    #[test]
    fn public_addresses_pass() {
        for address in [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "2606:4700:4700::1111",
            "2a00:1450:4009:81f::200e",
            "::ffff:8.8.8.8",
            "2002:0808:0808::1",
        ] {
            assert!(is_public(ip(address)), "{address}");
        }
    }

    #[test]
    fn this_computer_and_its_networks_do_not() {
        for address in [
            "0.0.0.0",
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "192.0.0.8",
            "192.0.2.1",
            "198.51.100.1",
            "203.0.113.1",
            "198.18.0.1",
            "224.0.0.251",
            "239.255.255.250",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "2001:db8::1",
            "2001::1",
            "3fff::1",
            "100::1",
            "::ffff:127.0.0.1",
            "::ffff:10.0.0.1",
            "::127.0.0.1",
            "64:ff9b::a00:1",
            "64:ff9b:1::1",
            "2002:c0a8:0101::1",
        ] {
            assert!(!is_public(ip(address)), "{address}");
        }
    }

    #[test]
    fn stand_ins_of_proxy_programs_pass_only_all_together() {
        assert!(check(&[ip("198.18.0.5")]).is_ok());
        assert!(check(&[ip("198.19.255.254"), ip("198.18.1.1")]).is_ok());
        assert!(check(&[ip("::ffff:198.18.0.7")]).is_ok());
        assert!(check(&[ip("198.18.0.5"), ip("10.0.0.1")]).is_err());
        assert!(check(&[ip("198.18.0.5"), ip("1.1.1.1")]).is_err());
        assert!(check(&[ip("198.20.0.1")]).is_ok());
    }

    #[test]
    fn one_address_that_is_not_public_refuses_them_all() {
        assert!(check(&[ip("1.1.1.1"), ip("2606:4700::1")]).is_ok());
        assert!(check(&[ip("1.1.1.1"), ip("192.168.0.1")]).is_err());
        assert!(check(&[ip("2606:4700::1"), ip("::1")]).is_err());
    }
}
