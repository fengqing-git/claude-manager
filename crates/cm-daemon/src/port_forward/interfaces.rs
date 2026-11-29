//! Native interface discovery; only explicitly assigned RFC 1918 IPv4 addresses qualify.

use std::io;
use std::net::Ipv4Addr;

use cm_proto::PortInterface;

pub(super) fn list() -> io::Result<Vec<PortInterface>> {
    let mut addresses = native()?;
    addresses.retain(|entry| {
        entry
            .address
            .parse::<Ipv4Addr>()
            .is_ok_and(|ip| ip.is_private())
    });
    addresses.sort_by(|a, b| a.address.cmp(&b.address).then(a.name.cmp(&b.name)));
    addresses.dedup_by(|a, b| a.address == b.address);
    Ok(addresses)
}

pub(super) fn allowed(address: &str, interfaces: &[PortInterface]) -> bool {
    address == "127.0.0.1"
        || address.parse::<Ipv4Addr>().is_ok_and(|ip| {
            ip.is_private()
                && ip.to_string() == address
                && interfaces.iter().any(|entry| entry.address == address)
        })
}

#[cfg(unix)]
#[allow(unsafe_code)]
fn native() -> io::Result<Vec<PortInterface>> {
    use std::ffi::CStr;
    let mut head = std::ptr::null_mut();
    // SAFETY: getifaddrs fills an owned list, released below on every successful path.
    if unsafe { libc::getifaddrs(&mut head) } != 0 {
        return Err(io::Error::last_os_error());
    }
    struct Addresses(*mut libc::ifaddrs);
    impl Drop for Addresses {
        fn drop(&mut self) {
            // SAFETY: this is the list returned by getifaddrs and it is released once.
            unsafe {
                libc::freeifaddrs(self.0);
            }
        }
    }
    let _owned = Addresses(head);
    let mut cursor = head;
    let mut result = Vec::new();
    while !cursor.is_null() {
        // SAFETY: cursor traverses the live native list.
        let entry = unsafe { &*cursor };
        if !entry.ifa_addr.is_null() && entry.ifa_flags & libc::IFF_UP as u32 != 0 {
            // SAFETY: family precedes every native sockaddr.
            let family = unsafe { (*entry.ifa_addr).sa_family };
            if i32::from(family) == libc::AF_INET {
                // SAFETY: AF_INET addresses have the sockaddr_in layout.
                let addr = unsafe { &*entry.ifa_addr.cast::<libc::sockaddr_in>() };
                let ip = Ipv4Addr::from(addr.sin_addr.s_addr.to_ne_bytes());
                if ip.is_private() && !entry.ifa_name.is_null() {
                    // SAFETY: getifaddrs provides a NUL-terminated interface name.
                    let name = unsafe { CStr::from_ptr(entry.ifa_name) }
                        .to_string_lossy()
                        .into_owned();
                    result.push(PortInterface {
                        name,
                        address: ip.to_string(),
                    });
                }
            }
        }
        cursor = entry.ifa_next;
    }
    Ok(result)
}

#[cfg(windows)]
#[allow(unsafe_code)]
fn native() -> io::Result<Vec<PortInterface>> {
    use windows_sys::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA, ERROR_SUCCESS};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
    };
    use windows_sys::Win32::NetworkManagement::Ndis::IfOperStatusUp;
    use windows_sys::Win32::Networking::WinSock::{AF_INET, IpDadStatePreferred, SOCKADDR_IN};
    let mut bytes = 16_384u32;
    for _ in 0..4 {
        let count = (bytes as usize).div_ceil(std::mem::size_of::<IP_ADAPTER_ADDRESSES_LH>());
        let mut buffer = vec![IP_ADAPTER_ADDRESSES_LH::default(); count];
        let head = buffer.as_mut_ptr();
        // SAFETY: aligned storage has at least bytes capacity and lives through traversal.
        let code = unsafe {
            GetAdaptersAddresses(u32::from(AF_INET), 0, std::ptr::null(), head, &mut bytes)
        };
        if code == ERROR_BUFFER_OVERFLOW && bytes <= 16 * 1024 * 1024 {
            continue;
        }
        if code == ERROR_NO_DATA {
            return Ok(Vec::new());
        }
        if code != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(code as i32));
        }
        let mut result = Vec::new();
        let mut adapter = head;
        while !adapter.is_null() {
            // SAFETY: native output links point into the live buffer.
            let entry = unsafe { &*adapter };
            if entry.OperStatus == IfOperStatusUp {
                let mut name = Vec::new();
                if !entry.FriendlyName.is_null() {
                    for offset in 0..1024 {
                        // SAFETY: FriendlyName is a NUL-terminated UTF-16 string in native output.
                        let unit = unsafe { *entry.FriendlyName.add(offset) };
                        if unit == 0 {
                            break;
                        }
                        name.push(unit);
                    }
                }
                let name = String::from_utf16_lossy(&name);
                let mut unicast = entry.FirstUnicastAddress;
                while !unicast.is_null() {
                    // SAFETY: unicast links belong to the live native buffer.
                    let address = unsafe { &*unicast };
                    let ptr = address.Address.lpSockaddr;
                    if address.DadState == IpDadStatePreferred && !ptr.is_null()
                        && address.Address.iSockaddrLength as usize >= std::mem::size_of::<SOCKADDR_IN>()
                        // SAFETY: every native sockaddr begins with its family.
                        && unsafe { (*ptr).sa_family } == AF_INET
                    {
                        // SAFETY: family and size establish the sockaddr_in layout.
                        let addr = unsafe { &*ptr.cast::<SOCKADDR_IN>() };
                        // SAFETY: all IN_ADDR union representations describe the same IPv4 bytes.
                        let ip = Ipv4Addr::from(unsafe { addr.sin_addr.S_un.S_addr }.to_ne_bytes());
                        if ip.is_private() {
                            result.push(PortInterface {
                                name: name.clone(),
                                address: ip.to_string(),
                            });
                        }
                    }
                    unicast = address.Next;
                }
            }
            adapter = entry.Next;
        }
        return Ok(result);
    }
    Err(io::Error::other(
        "network interfaces changed during discovery",
    ))
}

#[cfg(not(any(unix, windows)))]
fn native() -> io::Result<Vec<PortInterface>> {
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_exact_loopback_or_assigned_private_addresses_are_allowed() {
        let entries = vec![PortInterface {
            name: "Ethernet".into(),
            address: "192.168.1.2".into(),
        }];
        assert!(allowed("127.0.0.1", &entries));
        assert!(allowed("192.168.1.2", &entries));
        for address in [
            "0.0.0.0",
            "127.0.0.2",
            "::1",
            "8.8.8.8",
            "192.168.1.3",
            "192.168.01.2",
            "169.254.1.2",
        ] {
            assert!(!allowed(address, &entries), "{address}");
        }
        assert!(!allowed("192.168.1.2", &[]));
    }
}
