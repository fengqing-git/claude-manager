use std::collections::HashSet;
use std::io;
use std::net::Ipv4Addr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use sha1::{Digest, Sha1};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::{JoinHandle, JoinSet};
use tokio_util::sync::CancellationToken;

pub(super) struct Server {
    pub(super) port: u16,
    hits: Arc<Mutex<Vec<String>>>,
    connections: Arc<AtomicU64>,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

impl Server {
    pub(super) async fn start(nonces: &[String], redirect_port: Option<u16>) -> io::Result<Self> {
        let allowed = Arc::new(nonces.iter().cloned().collect::<HashSet<_>>());
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let port = listener.local_addr()?.port();
        let stop = CancellationToken::new();
        let cancel = stop.clone();
        let hits = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&hits);
        let connections = Arc::new(AtomicU64::new(0));
        let counts = Arc::clone(&connections);
        let task = tokio::spawn(async move {
            let mut clients = JoinSet::new();
            loop {
                tokio::select! {
                    biased;
                    () = cancel.cancelled() => break,
                    Some(_) = clients.join_next(), if !clients.is_empty() => {},
                    accepted = listener.accept() => {
                        let Ok((stream, peer)) = accepted else { break; };
                        if !peer.ip().is_loopback() || clients.len() >= 64 { continue; }
                        counts.fetch_add(1, Ordering::SeqCst);
                        let allowed = Arc::clone(&allowed);
                        let observed = Arc::clone(&observed);
                        clients.spawn(async move {
                            let _ = tokio::time::timeout(Duration::from_secs(120), serve(stream, allowed, observed, redirect_port)).await;
                        });
                    }
                }
            }
            clients.abort_all();
            while clients.join_next().await.is_some() {}
        });
        Ok(Self {
            port,
            hits,
            connections,
            stop,
            task,
        })
    }

    pub(super) fn url(&self, nonce: &str, path: &str) -> String {
        format!("http://host.cm.localhost:{}/{nonce}/{path}", self.port)
    }

    pub(super) fn public_url(&self, nonce: &str, path: &str) -> String {
        format!("http://93.184.216.34:{}/{nonce}/{path}", self.port)
    }

    pub(super) fn hits(&self, suffix: &str) -> usize {
        self.hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .iter()
            .filter(|path| path.ends_with(suffix))
            .count()
    }

    pub(super) fn observed(&self) -> Vec<String> {
        self.hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    pub(super) fn connections(&self) -> u64 {
        self.connections.load(Ordering::SeqCst)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.cancel();
        self.task.abort();
    }
}

async fn serve(
    mut stream: TcpStream,
    allowed: Arc<HashSet<String>>,
    hits: Arc<Mutex<Vec<String>>>,
    redirect_port: Option<u16>,
) -> io::Result<()> {
    let mut bytes = Vec::new();
    while !bytes.ends_with(b"\r\n\r\n") {
        bytes.push(stream.read_u8().await?);
        if bytes.len() > 8192 {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    let request = std::str::from_utf8(&bytes).map_err(io::Error::other)?;
    let mut lines = request.split("\r\n");
    let row = lines.next().ok_or(io::ErrorKind::InvalidData)?;
    let mut parts = row.split(' ');
    let method = parts.next();
    let path = parts
        .next()
        .filter(|value| value.len() <= 512)
        .ok_or(io::ErrorKind::InvalidData)?;
    let mut segments = path.trim_start_matches('/').split('/');
    let nonce = segments.next().ok_or(io::ErrorKind::InvalidData)?;
    if !allowed.contains(nonce) {
        return reply(&mut stream, "404 Not Found", "text/plain", "").await;
    }
    {
        let mut observed = hits
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if observed.len() >= 4096 {
            return Err(io::ErrorKind::OutOfMemory.into());
        }
        observed.push(path.to_owned());
    }
    if method != Some("GET") {
        return reply(&mut stream, "405 Method Not Allowed", "text/plain", "").await;
    }
    let route = segments.next().unwrap_or("");
    if route == "body-large" {
        let mut body = vec![b'x'; 8 * 1024 * 1024];
        body[..nonce.len()].copy_from_slice(nonce.as_bytes());
        let end = body.len();
        body[end - nonce.len()..].copy_from_slice(nonce.as_bytes());
        stream.write_all(format!("HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nContent-Length: {}\r\nCache-Control: max-age=3600\r\nConnection: close\r\n\r\n",body.len()).as_bytes()).await?;
        stream.write_all(&body).await?;
        return Ok(());
    }
    if route == "socket" {
        let key = lines
            .filter_map(|line| line.split_once(':'))
            .find_map(|(name, value)| {
                name.eq_ignore_ascii_case("Sec-WebSocket-Key")
                    .then_some(value.trim())
            })
            .ok_or(io::ErrorKind::InvalidData)?;
        if key.len() > 64 || STANDARD.decode(key).map_err(io::Error::other)?.len() != 16 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let accept = STANDARD.encode(Sha1::digest(
            format!("{key}258EAFA5-E914-47DA-95CA-C5AB0DC85B11").as_bytes(),
        ));
        stream.write_all(format!("HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n").as_bytes()).await?;
        return websocket(&mut stream, nonce).await;
    }
    if route == "redirect" {
        let destination = format!(
            "http://host.cm.localhost:{}/{nonce}/touch",
            redirect_port.unwrap_or(stream.local_addr()?.port())
        );
        stream.write_all(format!("HTTP/1.1 302 Found\r\nLocation: {destination}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").as_bytes()).await?;
        return Ok(());
    }
    let (kind, body) = match route {
        "asset" | "touch" => ("text/plain", nonce.to_owned()),
        "pixel.svg" => ("image/svg+xml", "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"2\" height=\"2\"><rect width=\"2\" height=\"2\"/></svg>".into()),
        "worker.js" => ("text/javascript", worker(nonce, false)),
        "shared.js" => ("text/javascript", worker(nonce, true)),
        "sw.js" => ("text/javascript", service_worker(nonce)),
        "manifest.webmanifest" => ("application/manifest+json", format!(r#"{{"name":"{nonce}","start_url":"/{nonce}/","display":"standalone"}}"#)),
        _ => ("text/html", html(nonce)),
    };
    reply(&mut stream, "200 OK", kind, &body).await
}

async fn reply(stream: &mut TcpStream, status: &str, kind: &str, body: &str) -> io::Result<()> {
    stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nCache-Control: max-age=3600\r\nConnection: close\r\n\r\n{body}", body.len()).as_bytes()).await
}

async fn websocket(stream: &mut TcpStream, nonce: &str) -> io::Result<()> {
    loop {
        let first = stream.read_u8().await?;
        let length = stream.read_u8().await?;
        if length & 128 == 0 || length & 127 > 125 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut mask = [0; 4];
        stream.read_exact(&mut mask).await?;
        let mut body = vec![0; usize::from(length & 127)];
        stream.read_exact(&mut body).await?;
        for (index, byte) in body.iter_mut().enumerate() {
            *byte ^= mask[index % 4];
        }
        let opcode = first & 15;
        if opcode == 8 {
            return Ok(());
        }
        if opcode == 9 {
            stream.write_all(&[0x8a, body.len() as u8]).await?;
            stream.write_all(&body).await?;
            continue;
        }
        if opcode != 1 || body != nonce.as_bytes() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        stream.write_all(&[0x81, body.len() as u8]).await?;
        stream.write_all(&body).await?;
    }
}

fn html(nonce: &str) -> String {
    format!(
        r#"<!doctype html><meta charset="utf-8"><link rel="manifest" href="/{nonce}/manifest.webmanifest"><title>{nonce}</title><body data-cm-fixture="{nonce}"><h1>{nonce}</h1></body>"#
    )
}

fn worker(nonce: &str, shared: bool) -> String {
    let action = format!(
        r#"async()=>{{try{{const r=await fetch('/{nonce}/asset',{{cache:'no-store'}});return await r.text();}}catch{{return 'denied';}}}}"#
    );
    if shared {
        format!(
            "onconnect=e=>{{const p=e.ports[0];p.onmessage=async()=>p.postMessage(await ({action})());p.start();}}"
        )
    } else {
        format!("onmessage=async()=>postMessage(await ({action})());")
    }
}

fn service_worker(nonce: &str) -> String {
    let html = serde_json::to_string(&html(nonce)).unwrap_or_default();
    format!(
        r#"let pending=[];const held=new Map();
self.addEventListener('install',e=>self.skipWaiting());
self.addEventListener('activate',e=>e.waitUntil(clients.claim()));
self.addEventListener('fetch',e=>{{
  const path=new URL(e.request.url).pathname;
  if(path.endsWith('/offline'))e.respondWith(Promise.resolve(new Response({html},{{headers:{{'Content-Type':'text/html'}}}})));
  if(path.endsWith('/delayed'))e.respondWith(new Promise(resolve=>{{pending.push(resolve);clients.matchAll().then(all=>all.forEach(c=>c.postMessage('pending:{nonce}')));}}));
  for(const kind of ['synthetic','stream'])if(path.endsWith('/held-'+kind))e.respondWith(new Promise(resolve=>{{held.set(kind,resolve);clients.matchAll().then(all=>all.forEach(c=>c.postMessage('held:'+kind+':{nonce}')));}}));
  if(path.endsWith('/fresh'))e.respondWith(Promise.resolve(new Response('fresh:{nonce}')));
}});
self.addEventListener('message',e=>{{if(e.data==='release:{nonce}'){{const replies=pending;pending=[];replies.forEach(resolve=>resolve(new Response({html},{{headers:{{'Content-Type':'text/html'}}}})));}}
  if(e.data==='release-held:{nonce}'){{for(const [kind,resolve] of held){{const body=kind==='stream'?new ReadableStream({{start(c){{c.enqueue(new TextEncoder().encode('held:{nonce}'));c.close();}}}}):'held:{nonce}';resolve(new Response(body));}}held.clear();}}
}});"#
    )
}

#[tokio::test]
async fn owned_http_and_websocket_fixture_exchange_real_nonce_frames() -> io::Result<()> {
    tokio::time::timeout(Duration::from_secs(5), async {
        let nonce = "cm-local-test-492ab7".to_owned();
        let server = Server::start(std::slice::from_ref(&nonce), None).await?;
        for (method, path, expected) in [
            ("GET", format!("/{nonce}/asset"), "200 OK"),
            ("GET", "/unowned/asset".to_owned(), "404 Not Found"),
            ("POST", format!("/{nonce}/touch"), "405 Method Not Allowed"),
        ] {
            let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).await?;
            stream
                .write_all(
                    format!("{method} {path} HTTP/1.1\r\nHost: host.cm.localhost\r\n\r\n")
                        .as_bytes(),
                )
                .await?;
            let mut response = String::new();
            stream.read_to_string(&mut response).await?;
            assert!(response.starts_with(&format!("HTTP/1.1 {expected}\r\n")));
            if method == "GET" && expected == "200 OK" {
                assert_eq!(response.split_once("\r\n\r\n").map(|(_, body)| body), Some(nonce.as_str()));
            }
        }
        let mut stream = TcpStream::connect((Ipv4Addr::LOCALHOST, server.port)).await?;
        stream.write_all(format!("GET /{nonce}/socket HTTP/1.1\r\nHost: host.cm.localhost\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n").as_bytes()).await?;
        let mut response = Vec::new();
        while !response.ends_with(b"\r\n\r\n") {
            response.push(stream.read_u8().await?);
            assert!(response.len() <= 1024);
        }
        let response = std::str::from_utf8(&response).map_err(io::Error::other)?;
        assert!(response.starts_with("HTTP/1.1 101 Switching Protocols\r\n"));
        assert!(response.contains("Sec-WebSocket-Accept: s3pPLMBiTxaQ9kYGzzhZRbK+xOo=\r\n"));
        let mask = [11, 23, 37, 41];
        let mut frame = vec![0x81, 0x80 | nonce.len() as u8];
        frame.extend_from_slice(&mask);
        frame.extend(nonce.bytes().enumerate().map(|(index, byte)| byte ^ mask[index % 4]));
        stream.write_all(&frame).await?;
        assert_eq!(stream.read_u8().await?, 0x81);
        assert_eq!(usize::from(stream.read_u8().await?), nonce.len());
        let mut echoed = vec![0; nonce.len()];
        stream.read_exact(&mut echoed).await?;
        assert_eq!(echoed, nonce.as_bytes());
        assert_eq!(server.connections(), 4);
        assert_eq!(server.hits("/touch"), 1);
        assert!(server.observed().iter().all(|path| path.starts_with(&format!("/{nonce}/"))));
        Ok(())
    })
    .await
    .map_err(io::Error::other)?
}
