//! A SOCKS5 proxy on 127.0.0.1 for tests (RFC 1928, RFC 1929). It records
//! every CONNECT and answers each destination as told; it never connects
//! anywhere itself.

use std::collections::HashMap;
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex};

use cm_netstack::{ProxyAuth, ProxyConfig};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::AbortHandle;
use zeroize::Zeroizing;

/// What a CONNECT asked for, as it arrived.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocksConnect {
    /// The domain name, or the address in text form.
    pub host: String,
    pub port: u16,
    /// Sent as a name (ATYP 3) rather than an address.
    pub is_domain: bool,
}

/// How the proxy answers a destination.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SocksReply {
    /// Refuses with this REP code (0x05 is "connection refused").
    Refuse(u8),
    /// Accepts and sends back whatever arrives.
    Echo,
    /// Accepts, reads one HTTP request and answers `200 OK` with this body.
    Http(String),
    /// Accepts, reads one HTTP request and answers with this, from the status line on.
    Raw(String),
    /// Accepts and answers every DNS question, as a resolver does over TCP, with this address.
    Dns(Ipv4Addr),
}

#[derive(Default)]
struct Shared {
    replies: HashMap<(String, u16), SocksReply>,
    connects: Vec<SocksConnect>,
    requests: Vec<(String, String)>,
    auth_failures: usize,
}

pub struct MockSocks {
    address: SocketAddr,
    credentials: Option<(String, String)>,
    shared: Arc<Mutex<Shared>>,
    accepting: AbortHandle,
}

impl MockSocks {
    /// A proxy without authentication.
    pub async fn start() -> Self {
        Self::launch(None).await
    }

    /// A proxy that accepts only this user name and password.
    pub async fn with_credentials(username: &str, password: &str) -> Self {
        Self::launch(Some((username.to_owned(), password.to_owned()))).await
    }

    async fn launch(credentials: Option<(String, String)>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let shared = Arc::new(Mutex::new(Shared::default()));
        let task = {
            let shared = Arc::clone(&shared);
            let credentials = credentials.clone();
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    let shared = Arc::clone(&shared);
                    let credentials = credentials.clone();
                    tokio::spawn(async move {
                        // A client that goes away mid-handshake is fine.
                        let _ = serve(stream, credentials, shared).await;
                    });
                }
            })
        };
        Self {
            address,
            credentials,
            shared,
            accepting: task.abort_handle(),
        }
    }

    pub fn address(&self) -> SocketAddr {
        self.address
    }

    /// Settings that reach this proxy, with its credentials if it has any.
    pub fn proxy(&self) -> ProxyConfig {
        ProxyConfig {
            host: self.address.ip().to_string(),
            port: self.address.port(),
            auth: self
                .credentials
                .as_ref()
                .map(|(username, password)| ProxyAuth {
                    username: username.clone(),
                    password: Zeroizing::new(password.clone()),
                }),
        }
    }

    /// Answers CONNECTs to `host:port` with `reply`; others are refused (REP 0x05).
    pub fn reply(&self, host: &str, port: u16, reply: SocksReply) {
        self.shared
            .lock()
            .unwrap()
            .replies
            .insert((host.to_owned(), port), reply);
    }

    pub fn connects(&self) -> Vec<SocksConnect> {
        self.shared.lock().unwrap().connects.clone()
    }

    /// Every HTTP request so far as it arrived, each with the host it was sent to.
    pub fn requests(&self) -> Vec<(String, String)> {
        self.shared.lock().unwrap().requests.clone()
    }

    pub fn auth_failures(&self) -> usize {
        self.shared.lock().unwrap().auth_failures
    }
}

impl Drop for MockSocks {
    fn drop(&mut self) {
        self.accepting.abort();
    }
}

async fn serve(
    mut stream: TcpStream,
    credentials: Option<(String, String)>,
    shared: Arc<Mutex<Shared>>,
) -> std::io::Result<()> {
    let mut greeting = [0u8; 2];
    stream.read_exact(&mut greeting).await?;
    let mut methods = vec![0u8; usize::from(greeting[1])];
    stream.read_exact(&mut methods).await?;
    let wanted = if credentials.is_some() { 0x02 } else { 0x00 };
    if greeting[0] != 5 || !methods.contains(&wanted) {
        stream.write_all(&[5, 0xff]).await?;
        return Ok(());
    }
    stream.write_all(&[5, wanted]).await?;
    if let Some((username, password)) = credentials {
        let mut version = [0u8; 2];
        stream.read_exact(&mut version).await?;
        let mut user = vec![0u8; usize::from(version[1])];
        stream.read_exact(&mut user).await?;
        let mut length = [0u8; 1];
        stream.read_exact(&mut length).await?;
        let mut pass = vec![0u8; usize::from(length[0])];
        stream.read_exact(&mut pass).await?;
        if user != username.as_bytes() || pass != password.as_bytes() {
            shared.lock().unwrap().auth_failures += 1;
            stream.write_all(&[1, 1]).await?;
            return Ok(());
        }
        stream.write_all(&[1, 0]).await?;
    }
    let mut head = [0u8; 4];
    stream.read_exact(&mut head).await?;
    let (host, is_domain) = match head[3] {
        1 => {
            let mut octets = [0u8; 4];
            stream.read_exact(&mut octets).await?;
            (Ipv4Addr::from(octets).to_string(), false)
        }
        3 => {
            let mut length = [0u8; 1];
            stream.read_exact(&mut length).await?;
            let mut name = vec![0u8; usize::from(length[0])];
            stream.read_exact(&mut name).await?;
            (String::from_utf8_lossy(&name).into_owned(), true)
        }
        4 => {
            let mut octets = [0u8; 16];
            stream.read_exact(&mut octets).await?;
            (Ipv6Addr::from(octets).to_string(), false)
        }
        _ => {
            stream.write_all(&reply_code(0x08)).await?;
            return Ok(());
        }
    };
    let mut port = [0u8; 2];
    stream.read_exact(&mut port).await?;
    let port = u16::from_be_bytes(port);
    if head[1] != 1 {
        stream.write_all(&reply_code(0x07)).await?;
        return Ok(());
    }
    let reply = {
        let mut shared = shared.lock().unwrap();
        shared.connects.push(SocksConnect {
            host: host.clone(),
            port,
            is_domain,
        });
        shared
            .replies
            .get(&(host.clone(), port))
            .cloned()
            .unwrap_or(SocksReply::Refuse(0x05))
    };
    match reply {
        SocksReply::Refuse(code) => stream.write_all(&reply_code(code)).await,
        SocksReply::Echo => {
            stream.write_all(&reply_code(0)).await?;
            let (mut reader, mut writer) = stream.split();
            tokio::io::copy(&mut reader, &mut writer).await.map(drop)
        }
        SocksReply::Http(body) => {
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            answer_http(stream, host, &response, &shared).await
        }
        SocksReply::Raw(response) => answer_http(stream, host, &response, &shared).await,
        SocksReply::Dns(address) => answer_dns(stream, address).await,
    }
}

async fn answer_http(
    mut stream: TcpStream,
    host: String,
    response: &str,
    shared: &Mutex<Shared>,
) -> std::io::Result<()> {
    stream.write_all(&reply_code(0)).await?;
    let mut request = Vec::new();
    let mut byte = [0u8; 1];
    while !request.ends_with(b"\r\n\r\n") && request.len() < 16 * 1024 {
        stream.read_exact(&mut byte).await?;
        request.push(byte[0]);
    }
    let request = String::from_utf8_lossy(&request).into_owned();
    shared.lock().unwrap().requests.push((host, request));
    stream.write_all(response.as_bytes()).await?;
    stream.shutdown().await
}

/// RFC 1035, section 4.2.2: each message comes after its length.
async fn answer_dns(mut stream: TcpStream, address: Ipv4Addr) -> std::io::Result<()> {
    stream.write_all(&reply_code(0)).await?;
    loop {
        let mut length = [0u8; 2];
        stream.read_exact(&mut length).await?;
        let mut message = vec![0u8; usize::from(u16::from_be_bytes(length))];
        stream.read_exact(&mut message).await?;
        // An answer to a recursive query: no error, one question, one answer.
        message[2..8].copy_from_slice(&[0x81, 0x80, 0, 1, 0, 1]);
        // Its name is the question's, then type A, class IN, a minute to live and four bytes.
        message.extend([0xc0, 0x0c, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4]);
        message.extend(address.octets());
        let length = u16::try_from(message.len()).unwrap_or(u16::MAX);
        stream.write_all(&length.to_be_bytes()).await?;
        stream.write_all(&message).await?;
    }
}

/// A reply with an all-zero IPv4 bind address.
fn reply_code(code: u8) -> [u8; 10] {
    [5, code, 0, 1, 0, 0, 0, 0, 0, 0]
}
