//! SOCKS5 client (RFC 1928, RFC 1929). This is the only code that opens network
//! connections, and it only ever connects to the configured proxy.

mod codec;
mod error;
mod handshake;

use std::fmt;
use std::io;
use std::net::{IpAddr, SocketAddr, SocketAddrV4, SocketAddrV6};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use socket2::{SockRef, TcpKeepalive};
use tokio::net::TcpStream;
use tokio::time::{Instant, timeout};
use tracing::debug;

use self::codec::Target;
pub use self::error::{ConnectError, GuestReject, Rep, Stage};
use crate::config::ProxyConfig;

const PROXY_TCP_TIMEOUT: Duration = Duration::from_secs(5);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_REPLY_TIMEOUT: Duration = Duration::from_secs(15);
const RESOLVED_TTL: Duration = Duration::from_secs(60);
const KEEPALIVE_IDLE: Duration = Duration::from_secs(60);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const KEEPALIVE_PROBES: u32 = 4;

/// A client for one proxy. It holds no connections, only the proxy's resolved address.
pub struct Socks5 {
    config: ProxyConfig,
    resolved: Mutex<Option<Resolved>>,
}

struct Resolved {
    addrs: Arc<[SocketAddr]>,
    expires: Instant,
}

impl fmt::Debug for Socks5 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Socks5")
            .field("host", &self.config.host)
            .field("port", &self.config.port)
            .finish_non_exhaustive()
    }
}

impl Socks5 {
    pub fn new(config: ProxyConfig) -> Self {
        Self {
            config,
            resolved: Mutex::new(None),
        }
    }

    pub fn config(&self) -> &ProxyConfig {
        &self.config
    }

    /// Connects to an IPv4 destination; the guest data path never uses names.
    pub async fn connect(&self, dst: SocketAddrV4) -> Result<TcpStream, ConnectError> {
        self.establish(Target::V4(dst)).await
    }

    /// Connects by host name (ATYP 3) so the name is resolved by the proxy, not locally.
    /// IP literals are sent as addresses. Meant for host-side relays only.
    pub async fn connect_domain(&self, host: &str, port: u16) -> Result<TcpStream, ConnectError> {
        let target = match host.parse::<IpAddr>() {
            Ok(IpAddr::V4(ip)) => Target::V4(SocketAddrV4::new(ip, port)),
            Ok(IpAddr::V6(ip)) => Target::V6(SocketAddrV6::new(ip, port, 0, 0)),
            Err(_) => Target::Domain(host, port),
        };
        self.establish(target).await
    }

    async fn establish(&self, target: Target<'_>) -> Result<TcpStream, ConnectError> {
        let mut stream = timeout(PROXY_TCP_TIMEOUT, self.open())
            .await
            .map_err(|_| ConnectError::Timeout(Stage::ProxyTcp))??;
        tune(&stream);
        timeout(
            HANDSHAKE_TIMEOUT,
            handshake::negotiate(&mut stream, self.config.auth.as_ref()),
        )
        .await
        .map_err(|_| ConnectError::Timeout(Stage::Handshake))??;
        timeout(
            CONNECT_REPLY_TIMEOUT,
            handshake::connect(&mut stream, target),
        )
        .await
        .map_err(|_| ConnectError::Timeout(Stage::ConnectReply))??;
        Ok(stream)
    }

    async fn open(&self) -> Result<TcpStream, ConnectError> {
        let addrs = self
            .proxy_addrs()
            .await
            .map_err(ConnectError::io(Stage::ProxyTcp))?;
        let mut last_error = io::Error::new(io::ErrorKind::NotFound, "proxy has no address");
        for addr in addrs.iter() {
            match TcpStream::connect(addr).await {
                Ok(stream) => return Ok(stream),
                Err(error) => {
                    debug!(%error, "a proxy address is unreachable");
                    last_error = error;
                }
            }
        }
        Err(ConnectError::ProxyIo {
            stage: Stage::ProxyTcp,
            source: last_error,
        })
    }

    /// The proxy's own host name is the only name ever resolved on the host.
    async fn proxy_addrs(&self) -> io::Result<Arc<[SocketAddr]>> {
        let host = self
            .config
            .host
            .trim_start_matches('[')
            .trim_end_matches(']');
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(Arc::from([SocketAddr::new(ip, self.config.port)]));
        }
        if let Some(cached) = self.resolved.lock().as_ref()
            && cached.expires > Instant::now()
        {
            return Ok(Arc::clone(&cached.addrs));
        }
        let addrs: Arc<[SocketAddr]> = tokio::net::lookup_host((host, self.config.port))
            .await?
            .collect();
        if addrs.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "proxy host name has no addresses",
            ));
        }
        *self.resolved.lock() = Some(Resolved {
            addrs: Arc::clone(&addrs),
            expires: Instant::now() + RESOLVED_TTL,
        });
        Ok(addrs)
    }
}

fn tune(stream: &TcpStream) {
    if let Err(error) = stream.set_nodelay(true) {
        debug!(%error, "could not disable Nagle on proxy connection");
    }
    let keepalive = TcpKeepalive::new()
        .with_time(KEEPALIVE_IDLE)
        .with_interval(KEEPALIVE_INTERVAL)
        .with_retries(KEEPALIVE_PROBES);
    if let Err(error) = SockRef::from(stream).set_tcp_keepalive(&keepalive) {
        debug!(%error, "could not enable keepalive on proxy connection");
    }
}
