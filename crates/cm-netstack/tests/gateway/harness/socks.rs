//! In-process SOCKS5 server on 127.0.0.1 with per-destination scripts. It records
//! every CONNECT so tests can prove that refused traffic never reached the proxy.

use std::collections::HashMap;
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use cm_netstack::{ProxyAuth, ProxyConfig};
use parking_lot::Mutex;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, Semaphore};
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

use super::resolver::MockResolver;

/// What the proxy does once it has read a CONNECT for a destination.
#[derive(Clone)]
pub enum Script {
    /// Succeed, then echo everything back.
    Echo,
    /// Succeed, then read and count bytes until EOF.
    Sink(Arc<AtomicU64>),
    /// Succeed, then send this many bytes, counting what the socket accepted.
    Source(usize, Arc<AtomicU64>),
    /// Succeed, then serve DNS over TCP.
    Dns(Arc<MockResolver>),
    /// Answer with this REP failure code.
    Fail(u8),
    /// Never answer; hold the connection until the client goes away.
    Hang,
    /// Succeed, then close at once, as a relay does when the server behind it is down.
    Close,
    /// Wait for a permit before answering, then continue with the inner script.
    Gate(Arc<Semaphore>, Box<Script>),
}

/// Misbehaviour applied to every new client connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    CloseMidHandshake,
    NoAcceptableMethod,
}

pub struct MockSocks {
    addr: SocketAddr,
    state: Arc<State>,
    accept: JoinHandle<()>,
}

struct State {
    credentials: Option<(String, String)>,
    scripts: Mutex<HashMap<SocketAddrV4, Script>>,
    default: Mutex<Script>,
    mode: Mutex<Mode>,
    connects: Mutex<Vec<SocketAddrV4>>,
    domain_connects: Mutex<Vec<(String, u16)>>,
    open: AtomicUsize,
    accepted: AtomicUsize,
    changed: Notify,
}

impl MockSocks {
    pub async fn start(credentials: Option<(&str, &str)>) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
            .await
            .expect("bind mock proxy");
        let addr = listener.local_addr().expect("local address");
        let state = Arc::new(State {
            credentials: credentials.map(|(user, pass)| (user.to_owned(), pass.to_owned())),
            scripts: Mutex::new(HashMap::new()),
            default: Mutex::new(Script::Echo),
            mode: Mutex::new(Mode::Normal),
            connects: Mutex::new(Vec::new()),
            domain_connects: Mutex::new(Vec::new()),
            open: AtomicUsize::new(0),
            accepted: AtomicUsize::new(0),
            changed: Notify::new(),
        });
        let accept = tokio::spawn(accept_loop(listener, Arc::clone(&state)));
        Self {
            addr,
            state,
            accept,
        }
    }

    pub fn config(&self) -> ProxyConfig {
        let auth = self
            .state
            .credentials
            .as_ref()
            .map(|(user, pass)| ProxyAuth {
                username: user.clone(),
                password: Zeroizing::new(pass.clone()),
            });
        ProxyConfig {
            host: self.addr.ip().to_string(),
            port: self.addr.port(),
            auth,
        }
    }

    pub fn script(&self, dst: SocketAddrV4, script: Script) {
        self.state.scripts.lock().insert(dst, script);
    }

    pub fn set_mode(&self, mode: Mode) {
        *self.state.mode.lock() = mode;
    }

    /// Every CONNECT target seen, in order.
    pub fn connects(&self) -> Vec<SocketAddrV4> {
        self.state.connects.lock().clone()
    }

    pub fn domain_connects(&self) -> Vec<(String, u16)> {
        self.state.domain_connects.lock().clone()
    }

    pub fn connects_to(&self, dst: SocketAddrV4) -> usize {
        self.state
            .connects
            .lock()
            .iter()
            .filter(|&&d| d == dst)
            .count()
    }

    pub fn accepted(&self) -> usize {
        self.state.accepted.load(Ordering::SeqCst)
    }

    /// Client connections currently open at the proxy.
    pub fn open_connections(&self) -> usize {
        self.state.open.load(Ordering::SeqCst)
    }

    /// Waits until `condition` holds, re-checking whenever the proxy sees activity.
    pub async fn wait_for(&self, limit: Duration, condition: impl Fn(&Self) -> bool) -> bool {
        let deadline = tokio::time::Instant::now() + limit;
        loop {
            let changed = self.state.changed.notified();
            if condition(self) {
                return true;
            }
            if tokio::time::timeout_at(deadline, changed).await.is_err() {
                return condition(self);
            }
        }
    }
}

impl Drop for MockSocks {
    fn drop(&mut self) {
        self.accept.abort();
    }
}

async fn accept_loop(listener: TcpListener, state: Arc<State>) {
    while let Ok((stream, _)) = listener.accept().await {
        state.accepted.fetch_add(1, Ordering::SeqCst);
        state.open.fetch_add(1, Ordering::SeqCst);
        state.changed.notify_waiters();
        let state = Arc::clone(&state);
        tokio::spawn(async move {
            serve(&state, stream).await;
            state.open.fetch_sub(1, Ordering::SeqCst);
            state.changed.notify_waiters();
        });
    }
}

async fn serve(state: &State, mut stream: TcpStream) {
    let mode = *state.mode.lock();
    let Some(()) = handshake(state, mode, &mut stream).await else {
        return;
    };
    let Some(dst) = read_request(state, &mut stream).await else {
        return;
    };
    let script = state
        .scripts
        .lock()
        .get(&dst)
        .cloned()
        .unwrap_or_else(|| state.default.lock().clone());
    run_script(script, stream).await;
}

async fn handshake(state: &State, mode: Mode, stream: &mut TcpStream) -> Option<()> {
    let mut head = [0u8; 2];
    stream.read_exact(&mut head).await.ok()?;
    let mut methods = vec![0u8; usize::from(head[1])];
    stream.read_exact(&mut methods).await.ok()?;
    match mode {
        Mode::CloseMidHandshake => return None,
        Mode::NoAcceptableMethod => {
            stream.write_all(&[5, 0xFF]).await.ok()?;
            return None;
        }
        Mode::Normal => {}
    }
    let Some((user, pass)) = &state.credentials else {
        stream.write_all(&[5, 0]).await.ok()?;
        return Some(());
    };
    if !methods.contains(&2) {
        stream.write_all(&[5, 0xFF]).await.ok()?;
        return None;
    }
    stream.write_all(&[5, 2]).await.ok()?;
    let mut version_and_len = [0u8; 2];
    stream.read_exact(&mut version_and_len).await.ok()?;
    let mut username = vec![0u8; usize::from(version_and_len[1])];
    stream.read_exact(&mut username).await.ok()?;
    let mut len = [0u8; 1];
    stream.read_exact(&mut len).await.ok()?;
    let mut password = vec![0u8; usize::from(len[0])];
    stream.read_exact(&mut password).await.ok()?;
    let is_valid = username == user.as_bytes() && password == pass.as_bytes();
    stream.write_all(&[1, u8::from(!is_valid)]).await.ok()?;
    is_valid.then_some(())
}

async fn read_request(state: &State, stream: &mut TcpStream) -> Option<SocketAddrV4> {
    let mut head = [0u8; 4];
    stream.read_exact(&mut head).await.ok()?;
    let dst = match head[3] {
        1 => {
            let mut addr = [0u8; 6];
            stream.read_exact(&mut addr).await.ok()?;
            SocketAddrV4::new(
                Ipv4Addr::new(addr[0], addr[1], addr[2], addr[3]),
                u16::from_be_bytes([addr[4], addr[5]]),
            )
        }
        3 => {
            let mut len = [0u8; 1];
            stream.read_exact(&mut len).await.ok()?;
            let mut name = vec![0u8; usize::from(len[0]) + 2];
            stream.read_exact(&mut name).await.ok()?;
            let port = u16::from_be_bytes([name[name.len() - 2], name[name.len() - 1]]);
            name.truncate(name.len() - 2);
            let host = String::from_utf8(name).ok()?;
            state.domain_connects.lock().push((host, port));
            state.changed.notify_waiters();
            stream
                .write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0])
                .await
                .ok()?;
            return None;
        }
        _ => return None,
    };
    state.connects.lock().push(dst);
    state.changed.notify_waiters();
    Some(dst)
}

async fn run_script(script: Script, mut stream: TcpStream) {
    // Bound address in replies: an IPv4 address, to exercise BND parsing.
    const SUCCESS: [u8; 10] = [5, 0, 0, 1, 127, 0, 0, 1, 0x1F, 0x90];
    let mut script = script;
    while let Script::Gate(gate, next) = script {
        // A client that gives up while we wait closes its connection.
        tokio::select! {
            permit = gate.acquire() => drop(permit),
            () = closed(&mut stream) => return,
        }
        script = *next;
    }
    if let Script::Fail(code) = script {
        let _ = stream.write_all(&[5, code, 0, 1, 0, 0, 0, 0, 0, 0]).await;
        return;
    }
    if !matches!(script, Script::Hang) && stream.write_all(&SUCCESS).await.is_err() {
        return;
    }
    match script {
        Script::Echo => {
            let (mut read, mut write) = stream.split();
            let _ = tokio::io::copy(&mut read, &mut write).await;
            let _ = write.shutdown().await;
        }
        Script::Sink(received) => {
            let mut buffer = [0u8; 16 * 1024];
            while let Ok(len @ 1..) = stream.read(&mut buffer).await {
                received.fetch_add(len as u64, Ordering::SeqCst);
            }
        }
        Script::Source(total, written) => {
            let chunk = [0x5Au8; 16 * 1024];
            let mut left = total;
            while left > 0 {
                let len = left.min(chunk.len());
                if stream.write_all(&chunk[..len]).await.is_err() {
                    return;
                }
                written.fetch_add(len as u64, Ordering::SeqCst);
                left -= len;
            }
            let _ = stream.shutdown().await;
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest).await;
        }
        Script::Dns(resolver) => resolver.serve(stream).await,
        Script::Hang => {
            let mut rest = Vec::new();
            let _ = stream.read_to_end(&mut rest).await;
        }
        Script::Fail(_) | Script::Gate(..) | Script::Close => {}
    }
}

/// Resolves when the client closes the connection; it sends nothing while waiting.
async fn closed(stream: &mut TcpStream) {
    let mut buffer = [0u8; 64];
    while let Ok(1..) = stream.read(&mut buffer).await {}
}
