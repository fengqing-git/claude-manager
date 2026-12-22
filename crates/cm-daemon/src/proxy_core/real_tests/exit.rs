//! A static exit: a SOCKS5 server with a password that writes down everything it is asked.
//! Any name leads to the local web service, the probe target to the local resolver, and
//! nothing else is let through.

use std::io;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};

use super::PROBE_TARGET;
use super::servers::Services;

pub(super) const USERNAME: &str = "static";
pub(super) const PASSWORD: &str = "exit-secret";
pub(super) const CONNECT: u8 = 1;

const VERSION: u8 = 5;
const PASSWORD_METHOD: u8 = 2;
const NO_METHOD: u8 = 0xff;
const GRANTED: u8 = 0;
const REFUSED: u8 = 5;

/// Where a request leads, the way the client put it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Target {
    /// Address type 3: looking the name up is left to the exit.
    Name(String),
    /// Address types 1 and 4.
    Address(IpAddr),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Request {
    pub(super) command: u8,
    pub(super) target: Target,
    pub(super) port: u16,
}

/// All the exit was asked so far.
#[derive(Debug, Clone, Default)]
pub(super) struct Seen {
    /// Who connected, once per connection.
    pub(super) peers: Vec<SocketAddr>,
    /// Connections that did not come out of the front.
    pub(super) strangers: usize,
    /// The user name and password of every login, right or wrong.
    pub(super) logins: Vec<(String, String)>,
    pub(super) requests: Vec<Request>,
}

impl Seen {
    /// Whether anybody logged in, and always as the exit's user with `password`.
    pub(super) fn only_logins_with(&self, password: &str) -> bool {
        !self.logins.is_empty()
            && self
                .logins
                .iter()
                .all(|(name, given)| name == USERNAME && given == password)
    }
}

pub(super) struct Exit {
    pub(super) port: u16,
    seen: Arc<Mutex<Seen>>,
    server: JoinHandle<()>,
}

impl Exit {
    pub(super) async fn start(services: Services) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let log = Arc::clone(&seen);
        let server = tokio::spawn(async move {
            let mut visits = JoinSet::new();
            while let Ok((client, peer)) = listener.accept().await {
                log.lock().unwrap().peers.push(peer);
                visits.spawn(visit(client, services, Arc::clone(&log)));
            }
        });
        Self { port, seen, server }
    }

    pub(super) fn seen(&self) -> Seen {
        self.seen.lock().unwrap().clone()
    }

    /// Closes the port and every connection.
    pub(super) async fn stop(&mut self) {
        self.server.abort();
        let _ = (&mut self.server).await;
    }
}

async fn visit(
    mut client: TcpStream,
    services: Services,
    seen: Arc<Mutex<Seen>>,
) -> io::Result<()> {
    if !is_from_front(&mut client).await? {
        seen.lock().unwrap().strangers += 1;
        return Ok(());
    }
    let [_, methods] = read::<2>(&mut client).await?;
    let mut offered = vec![0; usize::from(methods)];
    client.read_exact(&mut offered).await?;
    if !offered.contains(&PASSWORD_METHOD) {
        return client.write_all(&[VERSION, NO_METHOD]).await;
    }
    client.write_all(&[VERSION, PASSWORD_METHOD]).await?;

    let _version = client.read_u8().await?;
    let name = text(&mut client).await?;
    let password = text(&mut client).await?;
    let is_known = name == USERNAME && password == PASSWORD;
    seen.lock().unwrap().logins.push((name, password));
    client.write_all(&[1, u8::from(!is_known)]).await?;
    if !is_known {
        return Ok(());
    }

    let [_, command, _, kind] = read::<4>(&mut client).await?;
    let target = match kind {
        1 => Target::Address(read::<4>(&mut client).await?.into()),
        3 => Target::Name(text(&mut client).await?),
        _ => Target::Address(read::<16>(&mut client).await?.into()),
    };
    let port = client.read_u16().await?;
    let service = match &target {
        _ if command != CONNECT => None,
        Target::Name(_) => Some(services.http),
        Target::Address(address) => (*address == *PROBE_TARGET.ip()).then_some(services.dns),
    };
    seen.lock().unwrap().requests.push(Request {
        command,
        target,
        port,
    });
    let Some(service) = service else {
        return client.write_all(&reply(REFUSED)).await;
    };
    let mut service = TcpStream::connect((Ipv4Addr::LOCALHOST, service)).await?;
    client.write_all(&reply(GRANTED)).await?;
    tokio::io::copy_bidirectional(&mut client, &mut service).await?;
    Ok(())
}

/// Whether the connection opens with the PROXY protocol line the front puts ahead of its own.
/// Every peer is 127.0.0.1 here, so the address alone would not tell.
async fn is_from_front(client: &mut TcpStream) -> io::Result<bool> {
    let mut line = vec![client.read_u8().await?];
    if line != b"P" {
        return Ok(false);
    }
    while !line.ends_with(b"\r\n") {
        line.push(client.read_u8().await?);
    }
    Ok(line.starts_with(b"PROXY "))
}

async fn read<const LENGTH: usize>(client: &mut TcpStream) -> io::Result<[u8; LENGTH]> {
    let mut bytes = [0; LENGTH];
    client.read_exact(&mut bytes).await?;
    Ok(bytes)
}

/// A length byte and that much text.
async fn text(client: &mut TcpStream) -> io::Result<String> {
    let mut text = vec![0; usize::from(client.read_u8().await?)];
    client.read_exact(&mut text).await?;
    Ok(String::from_utf8_lossy(&text).into_owned())
}

/// The answer to a request, without a bound address.
fn reply(code: u8) -> [u8; 10] {
    [VERSION, code, 0, 1, 0, 0, 0, 0, 0, 0]
}
