//! Which side of the account's proxy a server's URL is on: this computer and its local
//! network are reached through Claude Manager; anything else the account reaches itself.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use cm_proto::McpRoute;
use url::{Host, Url};

/// Names that only mean something on this computer or its local network.
const LOCAL_SUFFIXES: &[&str] = &[".localhost", ".local", ".lan", ".home.arpa", ".internal"];

/// `Forwarded` for loopback, private, link-local, shared (CGNAT) and unspecified addresses,
/// `localhost`, local-network suffixes, and names without a dot; otherwise `Direct`.
pub(crate) fn classify(url: &Url) -> McpRoute {
    let is_local = match url.host() {
        Some(Host::Domain(name)) => is_local_name(name),
        Some(Host::Ipv4(address)) => is_local_v4(address),
        Some(Host::Ipv6(address)) => is_local_v6(address),
        None => false,
    };
    if is_local {
        McpRoute::Forwarded
    } else {
        McpRoute::Direct
    }
}

fn is_local_name(name: &str) -> bool {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    name == "localhost"
        || !name.contains('.')
        || LOCAL_SUFFIXES.iter().any(|suffix| name.ends_with(suffix))
}

fn is_local_v4(address: Ipv4Addr) -> bool {
    let [first, second, ..] = address.octets();
    address.is_loopback()
        || address.is_private()
        || address.is_link_local()
        || address.is_unspecified()
        || (first == 100 && (64..128).contains(&second))
}

fn is_local_v6(address: Ipv6Addr) -> bool {
    let first = address.segments()[0];
    address.is_loopback()
        || address.is_unspecified()
        || (first & 0xfe00) == 0xfc00
        || (first & 0xffc0) == 0xfe80
        || address.to_ipv4_mapped().is_some_and(is_local_v4)
}

/// Where this computer connects for a forwarded URL. The unspecified address means this
/// computer, which not every system accepts as a destination.
pub(crate) fn connect_target(url: &Url) -> Option<(String, u16)> {
    let port = url.port_or_known_default()?;
    let host = match url.host()? {
        Host::Domain(name) => name.to_owned(),
        Host::Ipv4(address) if address.is_unspecified() => Ipv4Addr::LOCALHOST.to_string(),
        Host::Ipv4(address) => address.to_string(),
        Host::Ipv6(address) if address.is_unspecified() => Ipv6Addr::LOCALHOST.to_string(),
        Host::Ipv6(address) => IpAddr::V6(address).to_string(),
    };
    Some((host, port))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(url: &str) -> McpRoute {
        classify(&Url::parse(url).unwrap())
    }

    #[test]
    fn this_computer_and_its_network_are_forwarded() {
        for url in [
            "http://localhost:3845/mcp",
            "http://LOCALHOST./sse",
            "http://unity.localhost:8080",
            "http://127.0.0.1:9222",
            "http://127.1:9222",
            "http://0x7f000001/",
            "http://0.0.0.0:6274",
            "http://10.1.2.3/",
            "http://172.20.0.5/",
            "http://192.168.1.10:8000/mcp",
            "http://169.254.1.1/",
            "http://100.101.102.103/",
            "http://[::1]:3000/",
            "http://[fd12::1]/",
            "http://[fe80::1]/",
            "http://[::ffff:192.168.1.2]/",
            "http://nas.local:5000/",
            "http://router.lan/",
            "http://printer.home.arpa/",
            "http://build.internal/",
            "http://devbox:7000/mcp",
        ] {
            assert_eq!(route(url), McpRoute::Forwarded, "{url}");
        }
    }

    #[test]
    fn the_internet_is_reached_directly() {
        for url in [
            "https://mcp.example.com/mcp",
            "https://api.githubcopilot.com/mcp/",
            "http://8.8.8.8/",
            "http://100.128.0.1/",
            "http://172.32.0.1/",
            "http://[2001:db8::1]/",
            "https://local.example.com/",
            "https://localhost.example.com/",
        ] {
            assert_eq!(route(url), McpRoute::Direct, "{url}");
        }
    }

    #[test]
    fn forwarded_connections_go_to_the_url_host_and_port() {
        let target = |url: &str| connect_target(&Url::parse(url).unwrap());
        assert_eq!(
            target("http://localhost/mcp"),
            Some(("localhost".into(), 80))
        );
        assert_eq!(
            target("https://192.168.1.2/mcp"),
            Some(("192.168.1.2".into(), 443))
        );
        assert_eq!(
            target("http://0.0.0.0:6274/"),
            Some(("127.0.0.1".into(), 6274))
        );
        assert_eq!(target("http://[::1]:3000/"), Some(("::1".into(), 3000)));
        assert_eq!(target("http://[::]:3000/"), Some(("::1".into(), 3000)));
    }
}
