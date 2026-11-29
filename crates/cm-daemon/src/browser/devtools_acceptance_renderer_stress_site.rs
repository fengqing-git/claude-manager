//! The owned sites: eight public IPv4 "sites" that exist only behind the account's SOCKS5
//! proxy (served inside the proxy connection, nothing leaves this computer) and one secure
//! `host.cm.localhost` origin reached through the account's local-service grant.

use std::collections::BTreeMap;
use std::io;
use std::io::Read as _;
use std::net::Ipv4Addr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_netstack::{NetConfig, NetStack, ProxyConfig};
use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;

use super::pages::{self, Role};

pub(super) const SITES: usize = 8;
const FIRST: [u8; 4] = [93, 184, 216, 34];
const CLIENTS: usize = 512;
const HEAD_LIMIT: usize = 16 * 1024;
const IDLE: Duration = Duration::from_secs(30);
const FONT_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Origin {
    Public(usize),
    Secure,
}

#[derive(Default)]
struct Counters {
    connections: AtomicU64,
    requests: AtomicU64,
    bytes: AtomicU64,
    not_found: AtomicU64,
    routes: Mutex<BTreeMap<String, u64>>,
    refused: Mutex<Vec<String>>,
    refused_count: AtomicU64,
}

struct Shared {
    nonce: String,
    port: u16,
    host_port: u16,
    fonts: Vec<Vec<u8>>,
    counters: Counters,
}

pub(super) struct Site {
    pub(super) network: Arc<NetStack>,
    pub(super) host_port: u16,
    shared: Arc<Shared>,
    stop: CancellationToken,
    tasks: Vec<JoinHandle<()>>,
}

pub(super) fn public_ip(site: usize) -> Ipv4Addr {
    let [a, b, c, d] = FIRST;
    Ipv4Addr::new(a, b, c, d + (site % SITES) as u8)
}

impl Site {
    pub(super) async fn start(nonce: String, fonts: Vec<Vec<u8>>) -> io::Result<Self> {
        let proxy = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let host = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = proxy.local_addr()?.port();
        let host_port = host.local_addr()?.port();
        let shared = Arc::new(Shared {
            nonce,
            port,
            host_port,
            fonts,
            counters: Counters::default(),
        });
        let stop = CancellationToken::new();
        let tasks = vec![
            tokio::spawn(accept(proxy, Arc::clone(&shared), stop.clone(), true)),
            tokio::spawn(accept(host, Arc::clone(&shared), stop.clone(), false)),
        ];
        Ok(Self {
            network: Arc::new(NetStack::new(NetConfig::new(ProxyConfig {
                host: "127.0.0.1".into(),
                port,
                auth: None,
            }))),
            host_port,
            shared,
            stop,
            tasks,
        })
    }

    pub(super) fn public_url(&self, site: usize, path: &str) -> String {
        public_url(&self.shared, site, path)
    }

    pub(super) fn secure_url(&self, path: &str) -> String {
        format!(
            "http://host.cm.localhost:{}/{}/{path}",
            self.shared.host_port, self.shared.nonce
        )
    }

    pub(super) fn observe(&self) -> Value {
        let counters = &self.shared.counters;
        json!({
            "connections": counters.connections.load(Ordering::Relaxed),
            "requests": counters.requests.load(Ordering::Relaxed),
            "bytes_served": counters.bytes.load(Ordering::Relaxed),
            "not_found": counters.not_found.load(Ordering::Relaxed),
            "routes": *counters.routes.lock().unwrap_or_else(PoisonError::into_inner),
            "refused_destinations": counters.refused_count.load(Ordering::Relaxed),
            "refused_examples": *counters.refused.lock().unwrap_or_else(PoisonError::into_inner),
            "fonts_served": self.shared.fonts.iter().map(Vec::len).collect::<Vec<_>>(),
        })
    }
}

impl Drop for Site {
    fn drop(&mut self) {
        self.stop.cancel();
        for task in &self.tasks {
            task.abort();
        }
    }
}

fn public_url(shared: &Shared, site: usize, path: &str) -> String {
    format!(
        "http://{}:{}/{}/{path}",
        public_ip(site),
        shared.port,
        shared.nonce
    )
}

async fn accept(listener: TcpListener, shared: Arc<Shared>, stop: CancellationToken, proxy: bool) {
    let mut clients = JoinSet::new();
    loop {
        tokio::select! {
            biased;
            () = stop.cancelled() => break,
            Some(_) = clients.join_next(), if !clients.is_empty() => {}
            accepted = listener.accept() => {
                let Ok((stream, peer)) = accepted else { break };
                if !peer.ip().is_loopback() || clients.len() >= CLIENTS {
                    continue;
                }
                shared.counters.connections.fetch_add(1, Ordering::Relaxed);
                let shared = Arc::clone(&shared);
                clients.spawn(async move {
                    let _ = if proxy {
                        relay(stream, &shared).await
                    } else {
                        serve(stream, &shared, Origin::Secure).await
                    };
                });
            }
        }
    }
    clients.abort_all();
    while clients.join_next().await.is_some() {}
}

async fn relay(mut stream: TcpStream, shared: &Shared) -> io::Result<()> {
    let mut header = [0; 2];
    stream.read_exact(&mut header).await?;
    if header[0] != 5 || header[1] == 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let mut methods = vec![0; usize::from(header[1])];
    stream.read_exact(&mut methods).await?;
    if !methods.contains(&0) {
        stream.write_all(&[5, 0xff]).await?;
        return Ok(());
    }
    stream.write_all(&[5, 0]).await?;
    let mut request = [0; 4];
    stream.read_exact(&mut request).await?;
    let (destination, site) = match request[3] {
        1 => {
            let mut address = [0; 4];
            stream.read_exact(&mut address).await?;
            let port = stream.read_u16().await?;
            let ip = Ipv4Addr::from(address);
            let site = (0..SITES).find(|site| public_ip(*site) == ip && port == shared.port);
            (format!("{ip}:{port}"), site)
        }
        3 => {
            let length = stream.read_u8().await?;
            let mut name = vec![0; usize::from(length)];
            stream.read_exact(&mut name).await?;
            let port = stream.read_u16().await?;
            (format!("{}:{port}", String::from_utf8_lossy(&name)), None)
        }
        4 => {
            let mut address = [0; 16];
            stream.read_exact(&mut address).await?;
            let port = stream.read_u16().await?;
            (
                format!("[{}]:{port}", std::net::Ipv6Addr::from(address)),
                None,
            )
        }
        _ => return Err(io::ErrorKind::InvalidData.into()),
    };
    let Some(site) = site.filter(|_| request[..3] == [5, 1, 0]) else {
        record_refused(&shared.counters, destination);
        stream.write_all(&[5, 2, 0, 1, 0, 0, 0, 0, 0, 0]).await?;
        return Ok(());
    };
    stream.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 0]).await?;
    serve(stream, shared, Origin::Public(site)).await
}

/// Records a destination the proxy refused, under its own lock scope so no guard is held
/// across an await.
fn record_refused(counters: &Counters, destination: String) {
    counters.refused_count.fetch_add(1, Ordering::Relaxed);
    let mut refused = counters
        .refused
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if refused.len() < 32 && !refused.contains(&destination) {
        refused.push(destination);
    }
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    stream: S,
    shared: &Shared,
    origin: Origin,
) -> io::Result<()> {
    let mut reader = BufReader::new(stream);
    for _ in 0..4096 {
        let Some((path, close)) = tokio::time::timeout(IDLE, head(&mut reader))
            .await
            .map_err(|_| io::Error::from(io::ErrorKind::TimedOut))??
        else {
            return Ok(());
        };
        let (status, kind, cache, body, route) = respond(shared, origin, &path);
        let counters = &shared.counters;
        counters.requests.fetch_add(1, Ordering::Relaxed);
        counters
            .bytes
            .fetch_add(body.len() as u64, Ordering::Relaxed);
        if status != "200 OK" {
            counters.not_found.fetch_add(1, Ordering::Relaxed);
        }
        *counters
            .routes
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(route.into())
            .or_default() += 1;
        let connection = if close { "close" } else { "keep-alive" };
        let stream = reader.get_mut();
        stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: {cache}\r\nConnection: {connection}\r\n\r\n", body.len()).as_bytes()).await?;
        stream.write_all(&body).await?;
        if close {
            return Ok(());
        }
    }
    Ok(())
}

/// The request path and whether the client asked to close; `None` at a clean end. The whole
/// header block is bounded; the body is ignored, as every fixture request is a GET.
async fn head<S: AsyncRead + AsyncWrite + Unpin>(
    reader: &mut BufReader<S>,
) -> io::Result<Option<(String, bool)>> {
    let mut block = Vec::new();
    while !block.ends_with(b"\r\n\r\n") {
        match reader.read_u8().await {
            Ok(byte) => block.push(byte),
            Err(error) if error.kind() == io::ErrorKind::UnexpectedEof => {
                return if block.is_empty() {
                    Ok(None)
                } else {
                    Err(error)
                };
            }
            Err(error) => return Err(error),
        }
        if block.len() > HEAD_LIMIT {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    let block =
        std::str::from_utf8(&block).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))?;
    let mut lines = block.split("\r\n");
    let first = lines.next().unwrap_or_default();
    let close = lines
        .filter_map(|line| line.split_once(':'))
        .any(|(name, value)| {
            name.eq_ignore_ascii_case("connection") && value.trim().eq_ignore_ascii_case("close")
        });
    let mut parts = first.split(' ');
    let path = match (parts.next(), parts.next()) {
        (Some("GET"), Some(path)) if path.len() <= 512 => path.to_owned(),
        _ => "/".to_owned(),
    };
    Ok(Some((path, close)))
}

type Response = (
    &'static str,
    &'static str,
    &'static str,
    Vec<u8>,
    &'static str,
);

fn respond(shared: &Shared, origin: Origin, path: &str) -> Response {
    let missing = (
        "404 Not Found",
        "text/plain",
        "no-store",
        Vec::new(),
        "not_found",
    );
    let Some(rest) = path
        .strip_prefix('/')
        .and_then(|path| path.strip_prefix(shared.nonce.as_str()))
        .and_then(|path| path.strip_prefix('/'))
    else {
        return missing;
    };
    let script = |body: String, route| {
        (
            "200 OK",
            "text/javascript",
            "no-store",
            body.into_bytes(),
            route,
        )
    };
    let segments: Vec<_> = rest.split('/').collect();
    match segments.as_slice() {
        ["doc", role, token, frames] => {
            document(shared, origin, role, token, frames).map_or(missing, |(role, body)| {
                (
                    "200 OK",
                    "text/html; charset=utf-8",
                    "no-store",
                    body.into_bytes(),
                    role,
                )
            })
        }
        ["worker.js"] => script(pages::worker(false), "worker"),
        ["shared.js"] => script(pages::worker(true), "shared_worker"),
        ["sw", token, "sw.js"] if pages::is_token(token) => {
            script(pages::service_worker(), "service_worker")
        }
        ["font", index] => index
            .parse::<usize>()
            .ok()
            .and_then(|index| shared.fonts.get(index))
            .map_or(missing, |font| {
                ("200 OK", "font/ttf", "max-age=3600", font.clone(), "font")
            }),
        _ => missing,
    }
}

fn document(
    shared: &Shared,
    origin: Origin,
    role: &str,
    token: &str,
    frames: &str,
) -> Option<(&'static str, String)> {
    let role = Role::parse(role)?;
    if !pages::is_token(token)
        || token.len() > 40
        || (role == Role::Secure) != (origin == Origin::Secure)
    {
        return None;
    }
    let sites: Vec<usize> = if frames == "-" {
        Vec::new()
    } else {
        frames
            .bytes()
            .map(|digit| digit.is_ascii_digit().then(|| usize::from(digit - b'0')))
            .collect::<Option<_>>()?
    };
    if sites.len() > 6
        || sites.iter().any(|site| *site >= SITES)
        || (role == Role::Frame && !sites.is_empty())
    {
        return None;
    }
    let urls: Vec<_> = sites
        .iter()
        .enumerate()
        .map(|(index, site)| public_url(shared, *site, &format!("doc/frame/{token}.f{index}/-")))
        .collect();
    Some((
        role.name(),
        pages::document(role, token, &shared.nonce, &urls, shared.fonts.len()),
    ))
}

/// The bounded font files the documents load: the configured ones, or a few of this
/// computer's own fonts when none are configured.
pub(super) fn load_fonts(configured: &[PathBuf]) -> io::Result<Vec<Vec<u8>>> {
    let candidates = if configured.is_empty() {
        system_fonts()?
    } else {
        configured.to_vec()
    };
    let mut fonts = Vec::new();
    for path in candidates {
        if fonts.len() == pages::WEB_FONTS.len() {
            break;
        }
        match read_font(&path) {
            Ok(font) => fonts.push(font),
            Err(error) if configured.is_empty() && error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("{}: {error}", path.display()),
                ));
            }
        }
    }
    if fonts.is_empty() {
        return Err(io::Error::other("no web font fixture could be loaded"));
    }
    Ok(fonts)
}

fn read_font(path: &Path) -> io::Result<Vec<u8>> {
    let file = std::fs::File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() < 12 || metadata.len() > FONT_LIMIT {
        return Err(io::Error::other(
            "a font fixture must be a regular file of at most 8 MiB",
        ));
    }
    let mut bytes = Vec::new();
    file.take(FONT_LIMIT + 1).read_to_end(&mut bytes)?;
    let known = [b"\0\x01\0\0", b"OTTO", b"true", b"wOFF", b"wOF2"];
    if bytes.len() as u64 != metadata.len() || !known.iter().any(|tag| bytes.starts_with(*tag)) {
        return Err(io::Error::other(
            "the font fixture changed or is not a single font",
        ));
    }
    Ok(bytes)
}

fn system_fonts() -> io::Result<Vec<PathBuf>> {
    #[cfg(target_os = "macos")]
    let (root, names) = (
        PathBuf::from("/System/Library/Fonts/Supplemental"),
        [
            "Arial.ttf",
            "Georgia.ttf",
            "Verdana.ttf",
            "Times New Roman.ttf",
        ],
    );
    #[cfg(windows)]
    let (root, names) = (
        cm_platform::command_prompt()?
            .parent()
            .and_then(Path::parent)
            .ok_or_else(|| io::Error::other("no Windows folder"))?
            .join("Fonts"),
        ["arial.ttf", "georgia.ttf", "verdana.ttf", "times.ttf"],
    );
    Ok(names.iter().map(|name| root.join(name)).collect())
}

#[cfg(test)]
#[path = "devtools_acceptance_renderer_stress_site_tests.rs"]
mod tests;
