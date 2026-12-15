//! SSH servers. A plugin adds only servers on the internet, reached straight from this
//! computer, and without what only the person gives: a note Claude reads, a trusted host key,
//! a key file on this computer, a password the daemon signs in with to install a key, accounts
//! that may use the server. It only takes accounts away; the daemon checks that again under its
//! lock (`SshServers::set_access`).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::Duration;

use cm_model::Host;
use cm_plugin_channel::ApiError;
use cm_proto::method::{SshServerAdd, SshServerList, SshServerSetAccess};
use cm_proto::{SshAuthInput, SshRoute};
use serde_json::Value;

use super::{Call, refused};

/// How long a host name may take to look up.
const LOOKUP_TIME: Duration = Duration::from_secs(5);

pub(super) async fn add(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let server = super::params::<SshServerAdd>(&params)?;
    let persons = [
        (!server.note.is_empty(), "note"),
        (server.host_key.is_some(), "hostKey"),
        (!server.accounts.is_empty(), "accounts"),
        (
            matches!(
                server.auth,
                SshAuthInput::KeyFile { .. }
                    | SshAuthInput::Generate {
                        install_password: Some(_)
                    }
            ),
            "auth",
        ),
    ];
    if let Some((_, field)) = persons.into_iter().find(|(given, _)| *given) {
        return Err(refused(
            "only_the_person",
            Some(field),
            "only the person gives a server's note, trusted host key, key file, password to sign \
             in with and accounts",
        ));
    }
    if server.route != SshRoute::Direct {
        return Err(refused(
            "direct_only",
            Some("route"),
            "plugins add servers reached straight from this computer",
        ));
    }
    // A host that is not a host lets the daemon say so.
    if let Ok(host) = Host::parse(&server.host)
        && !is_on_the_internet(&host, server.port).await
    {
        return Err(refused(
            "internet_only",
            Some("host"),
            "plugins add only servers on the internet, not on this computer or its networks",
        ));
    }
    call.daemon(params).await
}

pub(super) async fn set_access(call: &Call<'_>, params: Value) -> Result<Value, ApiError> {
    let access = super::params::<SshServerSetAccess>(&params)?;
    let servers = call.ask::<SshServerList>(&()).await?;
    let Some(server) = servers.iter().find(|server| server.id == access.server) else {
        return Err(ApiError::not_found("no such SSH server"));
    };
    if access
        .accounts
        .iter()
        .any(|account| !server.accounts.contains(account))
    {
        return Err(refused(
            "revokes_only",
            Some("accounts"),
            "only the person lets an account use an SSH server",
        ));
    }
    call.daemon(params).await
}

/// Whether every address `host` has is on the internet. A name that can't be looked up is
/// not known to be.
async fn is_on_the_internet(host: &Host, port: u16) -> bool {
    let addresses: Vec<IpAddr> = match host {
        Host::Ipv4(address) => vec![IpAddr::V4(*address)],
        Host::Ipv6(address) => vec![IpAddr::V6(*address)],
        Host::Domain(name) => {
            match tokio::time::timeout(LOOKUP_TIME, tokio::net::lookup_host((name.as_str(), port)))
                .await
            {
                Ok(Ok(found)) => found.map(|address| address.ip()).collect(),
                Ok(Err(_)) | Err(_) => return false,
            }
        }
    };
    !addresses.is_empty() && addresses.into_iter().all(is_public)
}

/// Not this computer, its networks, or addresses kept for special uses.
fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    let is_special = a == 0
        || address.is_loopback()
        || address.is_private()
        || address.is_link_local()
        // Shared address space, as carrier-grade NAT uses.
        || (a == 100 && (64..128).contains(&b))
        // Protocol assignments, documentation, benchmarking and the old 6to4 relays.
        || (a == 192 && b == 0 && (c == 0 || c == 2))
        || (a == 198 && (b == 18 || b == 19))
        || (a == 198 && b == 51 && c == 100)
        || (a == 203 && b == 0 && c == 113)
        || (a == 192 && b == 88 && c == 99)
        // Multicast, reserved and broadcast.
        || a >= 224;
    !is_special
}

/// Global unicast (`2000::/3`), without the ranges in it that stand for something else:
/// protocol assignments such as Teredo, documentation and 6to4, which carries IPv4 addresses.
fn is_public_v6(address: Ipv6Addr) -> bool {
    let [first, second, ..] = address.segments();
    let is_global_unicast = first & 0xe000 == 0x2000;
    let is_special = (first == 0x2001 && second < 0x0200)
        || (first == 0x2001 && second == 0x0db8)
        || first == 0x2002
        || (first == 0x3fff && second < 0x1000);
    is_global_unicast && !is_special
}

#[cfg(test)]
mod tests {
    use super::*;

    fn public(address: &str) -> bool {
        is_public(address.parse().unwrap())
    }

    #[test]
    fn addresses_on_the_internet_are_public() {
        for address in [
            "8.8.8.8",
            "1.1.1.1",
            "100.63.255.255",
            "100.128.0.1",
            "172.32.0.1",
            "198.20.0.1",
            "223.255.255.254",
            "2001:4860:4860::8888",
            "2606:4700:4700::1111",
            "2001:200::1",
        ] {
            assert!(public(address), "{address}");
        }
    }

    #[test]
    fn this_computer_its_networks_and_special_addresses_are_not() {
        for address in [
            "0.0.0.0",
            "0.1.2.3",
            "127.0.0.1",
            "127.255.0.1",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.255",
            "192.0.0.1",
            "192.0.2.1",
            "198.18.0.1",
            "198.51.100.1",
            "203.0.113.1",
            "192.88.99.1",
            "224.0.0.1",
            "240.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "::ffff:127.0.0.1",
            "::ffff:8.8.8.8",
            "64:ff9b::808:808",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "fec0::1",
            "ff02::1",
            "2001::1",
            "2001:db8::1",
            "2002:c0a8:101::1",
            "3fff::1",
            "4000::1",
        ] {
            assert!(!public(address), "{address}");
        }
    }

    #[tokio::test]
    async fn names_count_by_what_they_lead_to() {
        let local = Host::parse("localhost").unwrap();
        assert!(!is_on_the_internet(&local, 22).await);
        let unknown = Host::parse("no-such-host.invalid").unwrap();
        assert!(!is_on_the_internet(&unknown, 22).await);
        let address = Host::parse("[2001:4860:4860::8888]").unwrap();
        assert!(is_on_the_internet(&address, 22).await);
        let private = Host::parse("192.168.0.10").unwrap();
        assert!(!is_on_the_internet(&private, 22).await);
    }
}
