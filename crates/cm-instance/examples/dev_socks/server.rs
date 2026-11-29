//! A minimal SOCKS5 server (RFC 1928 CONNECT, RFC 1929 username/password).
//!
//! FOR LOCAL TESTING ONLY. It listens on 127.0.0.1 and dials every
//! destination directly from the Mac, so traffic through it leaves with the
//! Mac's own address: it stands in for a real proxy in tests, nothing more.
//!
//! The magic destination 1.2.3.4:5201 never leaves the process: it is a byte
//! source and sink for throughput tests. The client sends one line:
//! `send <bytes>` (we send that many zero bytes, then close) or `recv`
//! (we count bytes until EOF, then answer `<count>\n`).
//!
//! With a DNS-over-HTTPS bridge configured, CONNECTs to port 53 are answered
//! through it instead of being dialled (see `doh.rs`).
//!
//! For testing slow networks: `bandwidth` caps every connection's download rate,
//! and `stall_once` freezes the first connection to a matching host once it has
//! delivered `stall_after` bytes (it stays open, silent, until the client leaves).

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore};
use tokio::time::Instant;

use crate::doh;

pub const MAGIC: SocketAddrV4 = SocketAddrV4::new(Ipv4Addr::new(1, 2, 3, 4), 5201);
const MAX_CONNECTIONS: usize = 1024;
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
const DIAL_TIMEOUT: Duration = Duration::from_secs(10);
const CHUNK: usize = 256 * 1024;

pub struct Config {
    /// Required username and password; `None` accepts "no authentication".
    pub credentials: Option<(String, String)>,
    /// Appends one line per CONNECT: destination and outcome, never credentials.
    pub log: Option<PathBuf>,
    /// Answers DNS (port 53) through DNS over HTTPS instead of dialling it.
    pub dns_over_https: Option<doh::Bridge>,
    /// Most bytes per second sent to each client.
    pub bandwidth: Option<u64>,
    /// Freezes the first connection to a host containing this text.
    pub stall_once: Option<StallOnce>,
}

pub struct StallOnce {
    pub host: String,
    /// What the frozen connection delivers before it goes silent.
    pub after: u64,
    pub is_used: AtomicBool,
}

pub async fn serve(listener: TcpListener, config: Config) -> io::Result<()> {
    let config = Arc::new(config);
    let log = Arc::new(Mutex::new(match &config.log {
        Some(path) => Some(
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .await?,
        ),
        None => None,
    }));
    let permits = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    loop {
        let (stream, _) = listener.accept().await?;
        let Ok(permit) = Arc::clone(&permits).try_acquire_owned() else {
            continue;
        };
        let config = Arc::clone(&config);
        let log = Arc::clone(&log);
        tokio::spawn(async move {
            let _permit = permit;
            if let Err(error) = handle(stream, &config, &log).await {
                eprintln!("dev_socks: {error}");
            }
        });
    }
}

async fn handle(
    mut client: TcpStream,
    config: &Config,
    log: &Mutex<Option<tokio::fs::File>>,
) -> io::Result<()> {
    client.set_nodelay(true)?;
    let destination = tokio::time::timeout(HANDSHAKE_TIMEOUT, negotiate(&mut client, config))
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "handshake timed out"))??;
    let Some(destination) = destination else {
        return Ok(());
    };
    if destination == Destination::Ip(SocketAddr::V4(MAGIC)) {
        record(log, &destination, "magic").await;
        reply(&mut client, 0, None).await?;
        return serve_magic(client).await;
    }
    if let Some(bridge) = &config.dns_over_https
        && destination.port() == 53
    {
        record(log, &destination, "dns-over-https").await;
        reply(&mut client, 0, None).await?;
        return bridge.serve(client).await;
    }
    // Dial the name the address was looked up for, so a router that routes
    // by name treats this connection like the Mac's own (see `doh.rs`).
    let dialled = match (&destination, &config.dns_over_https) {
        (Destination::Ip(SocketAddr::V4(address)), Some(bridge)) => bridge
            .name_for(*address.ip())
            .map(|name| Destination::Name(name, address.port())),
        _ => None,
    };
    let target = dialled.as_ref().unwrap_or(&destination);
    let via = dialled
        .as_ref()
        .map(|name| format!(" via {name}"))
        .unwrap_or_default();
    match tokio::time::timeout(DIAL_TIMEOUT, dial(target)).await {
        Ok(Ok(mut upstream)) => {
            record(log, &destination, &format!("ok{via}")).await;
            upstream.set_nodelay(true)?;
            reply(&mut client, 0, upstream.local_addr().ok()).await?;
            let stall = config
                .stall_once
                .as_ref()
                .filter(|stall| target.to_string().contains(&stall.host));
            if config.bandwidth.is_none() && stall.is_none() {
                tokio::io::copy_bidirectional_with_sizes(&mut client, &mut upstream, CHUNK, CHUNK)
                    .await?;
                return Ok(());
            }
            let (mut client_reader, mut client_writer) = client.split();
            let (mut upstream_reader, mut upstream_writer) = upstream.split();
            let up = async {
                tokio::io::copy(&mut client_reader, &mut upstream_writer).await?;
                upstream_writer.shutdown().await
            };
            let down = shaped_copy(
                &mut upstream_reader,
                &mut client_writer,
                config.bandwidth,
                stall,
                log,
                &destination,
            );
            // Either side ending ends the connection.
            tokio::select! {
                result = up => result,
                result = down => result,
            }
        }
        Ok(Err(error)) => {
            record(log, &destination, &format!("failed: {error}")).await;
            reply(&mut client, rep_for(&error), None).await
        }
        Err(_) => {
            record(log, &destination, "timed out").await;
            reply(&mut client, 0x04, None).await
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
enum Destination {
    Ip(SocketAddr),
    Name(String, u16),
}

impl Destination {
    fn port(&self) -> u16 {
        match self {
            Self::Ip(address) => address.port(),
            Self::Name(_, port) => *port,
        }
    }
}

impl std::fmt::Display for Destination {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Ip(address) => write!(formatter, "{address}"),
            Self::Name(name, port) => write!(formatter, "{name}:{port}"),
        }
    }
}

/// Greeting, authentication and request. `None` when the client was refused.
async fn negotiate(client: &mut TcpStream, config: &Config) -> io::Result<Option<Destination>> {
    let mut header = [0u8; 2];
    client.read_exact(&mut header).await?;
    if header[0] != 5 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "not SOCKS5"));
    }
    let mut methods = vec![0u8; usize::from(header[1])];
    client.read_exact(&mut methods).await?;
    let wanted = if config.credentials.is_some() { 2 } else { 0 };
    if !methods.contains(&wanted) {
        client.write_all(&[5, 0xff]).await?;
        return Ok(None);
    }
    client.write_all(&[5, wanted]).await?;
    if let Some((user, password)) = &config.credentials {
        let mut version = [0u8; 2];
        client.read_exact(&mut version).await?;
        let mut name = vec![0u8; usize::from(version[1])];
        client.read_exact(&mut name).await?;
        let mut length = [0u8; 1];
        client.read_exact(&mut length).await?;
        let mut secret = vec![0u8; usize::from(length[0])];
        client.read_exact(&mut secret).await?;
        let is_valid =
            version[0] == 1 && same(&name, user.as_bytes()) && same(&secret, password.as_bytes());
        client.write_all(&[1, if is_valid { 0 } else { 1 }]).await?;
        if !is_valid {
            return Ok(None);
        }
    }
    let mut request = [0u8; 4];
    client.read_exact(&mut request).await?;
    if request[0] != 5 {
        return Err(io::Error::new(io::ErrorKind::InvalidData, "bad request"));
    }
    let destination = match request[3] {
        1 => {
            let mut octets = [0u8; 4];
            client.read_exact(&mut octets).await?;
            Destination::Ip(SocketAddr::new(
                IpAddr::from(octets),
                read_port(client).await?,
            ))
        }
        3 => {
            let mut length = [0u8; 1];
            client.read_exact(&mut length).await?;
            let mut name = vec![0u8; usize::from(length[0])];
            client.read_exact(&mut name).await?;
            let name = String::from_utf8(name)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad host name"))?;
            Destination::Name(name, read_port(client).await?)
        }
        4 => {
            let mut octets = [0u8; 16];
            client.read_exact(&mut octets).await?;
            Destination::Ip(SocketAddr::new(
                IpAddr::from(Ipv6Addr::from(octets)),
                read_port(client).await?,
            ))
        }
        _ => {
            reply(client, 0x08, None).await?;
            return Ok(None);
        }
    };
    if request[1] != 1 {
        reply(client, 0x07, None).await?;
        return Ok(None);
    }
    Ok(Some(destination))
}

async fn read_port(client: &mut TcpStream) -> io::Result<u16> {
    let mut port = [0u8; 2];
    client.read_exact(&mut port).await?;
    Ok(u16::from_be_bytes(port))
}

fn same(left: &[u8], right: &[u8]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .fold(0u8, |difference, (a, b)| difference | (a ^ b))
            == 0
}

async fn dial(destination: &Destination) -> io::Result<TcpStream> {
    match destination {
        Destination::Ip(address) => TcpStream::connect(address).await,
        Destination::Name(name, port) => TcpStream::connect((name.as_str(), *port)).await,
    }
}

/// Upstream to client at no more than `bandwidth` bytes per second; a matching
/// `stall` freezes the copy once (the client then waits for data that never comes).
async fn shaped_copy<R, W>(
    reader: &mut R,
    writer: &mut W,
    bandwidth: Option<u64>,
    stall: Option<&StallOnce>,
    log: &Mutex<Option<tokio::fs::File>>,
    destination: &Destination,
) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let started = Instant::now();
    let mut sent = 0u64;
    let mut buffer = vec![0u8; 16 * 1024];
    loop {
        if let Some(stall) = stall
            && sent >= stall.after
            && !stall.is_used.swap(true, Ordering::SeqCst)
        {
            record(log, destination, &format!("stalled after {sent} bytes")).await;
            return std::future::pending().await;
        }
        let read = reader.read(&mut buffer).await?;
        if read == 0 {
            return writer.shutdown().await;
        }
        writer.write_all(&buffer[..read]).await?;
        sent += read as u64;
        if let Some(rate) = bandwidth.filter(|rate| *rate > 0) {
            let due = Duration::from_secs_f64(sent as f64 / rate as f64);
            tokio::time::sleep_until(started + due).await;
        }
    }
}

fn rep_for(error: &io::Error) -> u8 {
    match error.kind() {
        io::ErrorKind::ConnectionRefused => 0x05,
        io::ErrorKind::NetworkUnreachable => 0x03,
        io::ErrorKind::HostUnreachable | io::ErrorKind::NotFound => 0x04,
        _ => 0x01,
    }
}

async fn reply(client: &mut TcpStream, rep: u8, bound: Option<SocketAddr>) -> io::Result<()> {
    let mut message = vec![5, rep, 0];
    match bound {
        Some(SocketAddr::V6(address)) => {
            message.push(4);
            message.extend_from_slice(&address.ip().octets());
            message.extend_from_slice(&address.port().to_be_bytes());
        }
        Some(SocketAddr::V4(address)) => {
            message.push(1);
            message.extend_from_slice(&address.ip().octets());
            message.extend_from_slice(&address.port().to_be_bytes());
        }
        None => message.extend_from_slice(&[1, 0, 0, 0, 0, 0, 0]),
    }
    client.write_all(&message).await
}

async fn record(log: &Mutex<Option<tokio::fs::File>>, destination: &Destination, outcome: &str) {
    let mut log = log.lock().await;
    if let Some(file) = log.as_mut() {
        let line = format!("CONNECT {destination} {outcome}\n");
        let _ = file.write_all(line.as_bytes()).await;
    }
}

async fn serve_magic(client: TcpStream) -> io::Result<()> {
    let mut client = BufReader::new(client);
    let mut line = String::new();
    (&mut client).take(64).read_line(&mut line).await?;
    let command: Vec<&str> = line.split_whitespace().collect();
    match command.as_slice() {
        ["send", count] => {
            let mut remaining: u64 = count
                .parse()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad byte count"))?;
            let zeros = vec![0u8; CHUNK];
            while remaining > 0 {
                let size = usize::try_from(remaining.min(CHUNK as u64)).unwrap_or(CHUNK);
                client.get_mut().write_all(&zeros[..size]).await?;
                remaining -= size as u64;
            }
            client.get_mut().shutdown().await
        }
        ["recv"] => {
            let mut buffer = vec![0u8; CHUNK];
            let mut total = 0u64;
            loop {
                let read = client.read(&mut buffer).await?;
                if read == 0 {
                    break;
                }
                total += read as u64;
            }
            client
                .get_mut()
                .write_all(format!("{total}\n").as_bytes())
                .await?;
            client.get_mut().shutdown().await
        }
        _ => Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unknown magic command",
        )),
    }
}
