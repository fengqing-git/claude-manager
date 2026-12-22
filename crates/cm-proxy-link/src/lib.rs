//! Reads proxy share links (`socks5://`, `vless://`, `vmess://`, `hy2://`, …), WireGuard
//! profiles and Xray outbound JSON into what Claude Manager stores: a secret-free summary for
//! the proxy record, and either SOCKS5 credentials (dialed by the network gateway itself) or a
//! validated Xray config fragment (run by the bundled Xray-core). A SOCKS5 server that is
//! reached through a front node is such a fragment too, and so are saved proxies joined into one
//! route. Pure: no I/O, no logging of its input.

use std::num::NonZeroU16;

use cm_model::{Host, ProxyCredentials, ProxyProtocol};

mod error;
mod fragment;
mod names;
mod node;
mod route;
mod schemes;
mod spec;
mod stream;
mod summary;
mod text;
mod uri;
mod validate;

pub use error::{ChainProblem, LinkError};
pub use route::{Hop, SocksExit};
pub use spec::CoreSpec;
pub use summary::Summary;

/// The tag of the outbound every fragment's traffic enters through.
pub const ENTRY_TAG: &str = "proxy";

/// Longest input accepted, in bytes.
pub const MAX_INPUT: usize = 16 * 1024;

/// Longest fragment stored, in bytes of compact JSON: hidden proxies keep it in a Windows
/// credential, which holds at most 2,560 bytes.
pub const MAX_SPEC: usize = 1536;

/// Most servers one node goes through, the exit included.
pub const MAX_SERVERS: usize = 8;

/// A proxy read from a link or JSON.
#[derive(Debug)]
pub struct ParsedLink {
    pub protocol: ProxyProtocol,
    /// The server the proxy connects to: shown in the UI, used for its location.
    pub host: Host,
    pub port: NonZeroU16,
    /// Short and secret-free, such as "REALITY · Vision" or "WebSocket · TLS". A SOCKS5 server
    /// has one only behind a front node.
    pub detail: Option<String>,
    /// The link's own name (`#fragment`, VMess `ps`, a WireGuard comment), when it has one.
    pub name: Option<String>,
    pub secret: LinkSecret,
}

#[derive(Debug)]
pub enum LinkSecret {
    /// SOCKS5: the network gateway dials the server itself.
    Socks(Option<ProxyCredentials>),
    /// Everything else runs in Xray-core, SOCKS5 behind a front node included.
    Core(CoreSpec),
}

/// Reads a share link, a WireGuard profile (`[Interface]`/`[Peer]`), bare `host:port`,
/// `host:port:user:pass` or `user:pass@host:port` (SOCKS5), or Xray JSON: a single outbound,
/// or `{"outbounds": [...]}`.
pub fn parse(input: &str) -> Result<ParsedLink, LinkError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(LinkError::Empty);
    }
    if text.len() > MAX_INPUT {
        return Err(LinkError::TooLong);
    }
    match schemes::read(text)? {
        schemes::Parsed::Socks(socks) => Ok(ParsedLink {
            protocol: ProxyProtocol::Socks5,
            host: socks.host,
            port: socks.port,
            detail: None,
            name: socks.name,
            secret: LinkSecret::Socks(socks.credentials),
        }),
        schemes::Parsed::Core { fragment, name } => {
            let spec = CoreSpec::build(fragment.into_value())?;
            let summary = spec.summary().clone();
            Ok(ParsedLink {
                protocol: summary.protocol,
                host: summary.host,
                port: summary.port,
                detail: summary.detail,
                name,
                secret: LinkSecret::Core(spec),
            })
        }
    }
}

/// Whether traffic to the node travels unencrypted (VLESS or Trojan without TLS or REALITY),
/// so the UI can warn. Xray can't skip certificate checks: links asking it to are read with
/// verification on.
pub fn is_insecure(spec: &CoreSpec) -> bool {
    spec.summary().is_insecure
}
