//! SOCKS5 client (RFC 1928, RFC 1929). This is the only code that opens network
//! connections, and it only ever connects to the configured proxy.

mod codec;
mod error;
mod handshake;

use std::fmt;
use std::future::Future;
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
use crate::race::first_ok;

const PROXY_TCP_TIMEOUT: Duration = Duration::from_secs(5);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const CONNECT_REPLY_TIMEOUT: Duration = Duration::from_secs(15);
const RESOLVED_TTL: Duration = Duration::from_secs(60);
/// How long one address of the proxy is tried alone before the next is tried as well.
const HEAD_START: Duration = Duration::from_millis(250);
/// The same for the address that worked last: a proxy far away must not be sent two
/// connections for every one that is needed.
const KNOWN_HEAD_START: Duration = Duration::from_secs(1);
const KEEPALIVE_IDLE: Duration = Duration::from_secs(60);
const KEEPALIVE_INTERVAL: Duration = Duration::from_secs(15);
const KEEPALIVE_PROBES: u32 = 4;

/// A client for one proxy. It holds no connections, only the proxy's resolved addresses.
pub struct Socks5 {
    config: ProxyConfig,
    resolved: Mutex<Option<Resolved>>,
    /// The address that spoke SOCKS last, tried first from then on.
    known: Mutex<Option<SocketAddr>>,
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
            known: Mutex::new(None),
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
        let (addr, mut stream) = timeout(PROXY_TCP_TIMEOUT, self.open())
            .await
            .map_err(|_| ConnectError::Timeout(Stage::ProxyTcp))??;
        tune(&stream);
        let negotiated = timeout(
            HANDSHAKE_TIMEOUT,
            handshake::negotiate(&mut stream, self.config.auth.as_ref()),
        )
        .await
        .unwrap_or(Err(ConnectError::Timeout(Stage::Handshake)));
        self.remember(addr, negotiated.is_ok());
        negotiated?;
        timeout(
            CONNECT_REPLY_TIMEOUT,
            handshake::connect(&mut stream, target),
        )
        .await
        .map_err(|_| ConnectError::Timeout(Stage::ConnectReply))??;
        Ok(stream)
    }

    async fn open(&self) -> Result<(SocketAddr, TcpStream), ConnectError> {
        let connecting = async {
            let addrs = self.proxy_addrs().await?;
            self.connect_any(&addrs, TcpStream::connect).await
        };
        connecting.await.map_err(ConnectError::io(Stage::ProxyTcp))
    }

    /// Connects to whichever address accepts first. One where nothing listens may take
    /// seconds to say so, as `[::1]` does on Windows, so the next does not wait for that.
    async fn connect_any<S, F>(
        &self,
        addrs: &[SocketAddr],
        connect: impl Fn(SocketAddr) -> F,
    ) -> io::Result<(SocketAddr, S)>
    where
        F: Future<Output = io::Result<S>>,
    {
        let known = self.known.lock().filter(|known| addrs.contains(known));
        let others = addrs.iter().copied().filter(|&addr| Some(addr) != known);
        let attempts = known
            .map(|addr| (addr, KNOWN_HEAD_START))
            .into_iter()
            .chain(others.map(|addr| (addr, HEAD_START)))
            .map(|(addr, head_start)| {
                let connecting = connect(addr);
                let attempt = async move {
                    let result = connecting.await;
                    if let Err(error) = &result {
                        debug!(%error, "a proxy address is unreachable");
                    }
                    result.map(|stream| (addr, stream))
                };
                (attempt, head_start)
            })
            .collect();
        first_ok(attempts).await.unwrap_or_else(|| {
            Err(io::Error::new(
                io::ErrorKind::NotFound,
                "proxy has no address",
            ))
        })
    }

    /// Whatever listens at an address may accept a connection and still be no proxy.
    fn remember(&self, addr: SocketAddr, is_proxy: bool) {
        let mut known = self.known.lock();
        if is_proxy {
            *known = Some(addr);
        } else if *known == Some(addr) {
            *known = None;
        }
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

/// Logs in to a SOCKS5 server over a connection that already leads to it, such as one made
/// through another proxy, and asks it for nothing.
pub async fn log_in<S>(
    stream: &mut S,
    auth: Option<&crate::config::ProxyAuth>,
) -> Result<(), ConnectError>
where
    S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin,
{
    timeout(HANDSHAKE_TIMEOUT, handshake::negotiate(stream, auth))
        .await
        .map_err(|_| ConnectError::Timeout(Stage::Handshake))?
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

#[cfg(test)]
mod tests;
