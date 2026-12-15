//! Relays TCP connections on 127.0.0.1 to the Claude Manager daemon already running for this
//! user: every connection gets a daemon connection of its own, and bytes pass unchanged both
//! ways. Another computer reaches the port through an SSH local forward and talks to this
//! computer's daemon as if it were its own (`scripts/remote-app/deploy-relay.sh` puts the
//! relay on a Windows PC). Not part of any release.
//!
//! It never starts, replaces or stops a daemon: at start it shakes hands once to see that the
//! daemon of the current profile (`CM_PROFILE`, `CM_HOME`, as `ConnectOptions::from_env`)
//! answers, and after that it only carries bytes.
//!
//! ```text
//! cargo xwin build --release --target x86_64-pc-windows-msvc -p cm-client --example ipc_relay
//! ipc_relay --listen 127.0.0.1:<port>
//! ```
//!
//! Standard output, one line each, in this order:
//! - `DAEMON <version>` once the daemon answered, or `NO_DAEMON` and exit code 4. A daemon of
//!   another protocol version is named too, then the relay exits with code 6: clients built
//!   with it could only ask that daemon to shut down.
//! - `LISTENING 127.0.0.1:<port>` once it accepts connections, or `PORT_BUSY` and exit code 3.
//!
//! Standard error has `OPEN #<n> peer=<address>` and
//! `CLOSE #<n> to_daemon=<bytes> to_client=<bytes> secs=<seconds> end=<why>[ detail=<text>]`
//! per connection; other lines start with `ipc_relay:`. When standard input ends, which is the
//! SSH session going away, the relay closes every connection and exits with code 0. Wrong
//! arguments exit with code 2, anything else that stops it early with code 5.

use std::fmt::Display;
use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use cm_client::Paths;
use cm_platform::ipc;
use cm_proto::{
    ClientHello, ClientKind, Frame, FrameCodec, HANDSHAKE_TIMEOUT, Hello, PROTOCOL_VERSION,
    ServerHello, VERSION,
};
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::tcp::OwnedReadHalf;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{oneshot, watch};
use tokio::task::JoinSet;
use tokio_util::codec::Framed;

const USAGE: &str = "usage: ipc_relay --listen 127.0.0.1:<port>";
const CHUNK: usize = 64 * 1024;
/// How long a connection whose daemon side ended waits for its client to close.
const LINGER: Duration = Duration::from_secs(3);
/// How long the relay waits for its connections to close once standard input ended.
const QUIT_WAIT: Duration = Duration::from_secs(5);
/// How long to keep trying while every instance of the daemon's pipe is taken.
const BUSY_WAIT: Duration = Duration::from_secs(5);
const BUSY_RETRY: Duration = Duration::from_millis(20);

enum Failure {
    Usage(String),
    NoDaemon,
    OtherProtocol,
    PortBusy,
    Other(String),
}

impl Failure {
    fn exit(self) -> ExitCode {
        match self {
            Self::Usage(message) => {
                note(format_args!("{message}\n{USAGE}"));
                ExitCode::from(2)
            }
            Self::PortBusy => {
                say("PORT_BUSY");
                ExitCode::from(3)
            }
            Self::NoDaemon => {
                say("NO_DAEMON");
                ExitCode::from(4)
            }
            Self::Other(message) => {
                note(format_args!("ipc_relay: {message}"));
                ExitCode::from(5)
            }
            Self::OtherProtocol => ExitCode::from(6),
        }
    }
}

/// A line for the script that started the relay; its end may be gone already.
fn say(line: impl Display) {
    let mut out = io::stdout().lock();
    let _ = writeln!(out, "{line}");
    let _ = out.flush();
}

fn note(line: impl Display) {
    let _ = writeln!(io::stderr().lock(), "{line}");
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => failure.exit(),
    }
}

async fn run() -> Result<(), Failure> {
    let listen = parse(std::env::args().skip(1))?;
    let input_ended = watch_input();
    let endpoint = endpoint().map_err(Failure::Other)?;
    note(format_args!(
        "ipc_relay: daemon endpoint {}",
        endpoint.display()
    ));
    check_daemon(&endpoint).await?;
    let listener = match TcpListener::bind(listen).await {
        Ok(listener) => listener,
        Err(error) if is_port_taken(&error) => {
            note(format_args!("ipc_relay: {listen}: {error}"));
            return Err(Failure::PortBusy);
        }
        Err(error) => {
            return Err(Failure::Other(format!(
                "cannot listen on {listen}: {error}"
            )));
        }
    };
    let local = listener
        .local_addr()
        .map_err(|error| Failure::Other(error.to_string()))?;
    say(format_args!("LISTENING {local}"));
    serve(listener, endpoint, input_ended).await;
    Ok(())
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<SocketAddrV4, Failure> {
    let mut listen = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--listen" => {
                let value = args
                    .next()
                    .ok_or_else(|| Failure::Usage("--listen needs a value".into()))?;
                listen = Some(value);
            }
            other => return Err(Failure::Usage(format!("unknown argument {other:?}"))),
        }
    }
    let value = listen.ok_or_else(|| Failure::Usage("--listen is required".into()))?;
    match value.parse::<SocketAddrV4>() {
        Ok(address) if *address.ip() == Ipv4Addr::LOCALHOST => Ok(address),
        _ => Err(Failure::Usage(format!(
            "--listen takes 127.0.0.1:<port> only, not {value:?}"
        ))),
    }
}

/// The daemon endpoint of the current profile, worked out as `ConnectOptions::from_env` does.
fn endpoint() -> Result<PathBuf, String> {
    let paths = Paths::from_env().map_err(|error| error.to_string())?;
    paths
        .check_socket_path()
        .map_err(|error| error.to_string())?;
    Ok(paths.socket())
}

/// Ends once standard input has; nothing read from it is used.
fn watch_input() -> oneshot::Receiver<()> {
    let (ended, receiver) = oneshot::channel();
    std::thread::spawn(move || {
        let mut input = io::stdin().lock();
        let mut buffer = [0u8; 4096];
        loop {
            match input.read(&mut buffer) {
                Ok(0) => break,
                Ok(_) => {}
                Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(_) => break,
            }
        }
        let _ = ended.send(());
    });
    receiver
}

/// Shakes hands once, as a command line client, then hangs up without asking for anything.
async fn check_daemon(endpoint: &Path) -> Result<(), Failure> {
    let answer = match tokio::time::timeout(HANDSHAKE_TIMEOUT, greet(endpoint)).await {
        Ok(answer) => answer,
        Err(_) => Err("the daemon did not answer the handshake in time".to_owned()),
    };
    match answer {
        Ok(ServerHello::Welcome(welcome)) => {
            say(format_args!("DAEMON {}", welcome.daemon_version));
            note(format_args!(
                "ipc_relay: daemon {} protocol {} pid {} busy {} outdated {}",
                welcome.daemon_version,
                welcome.protocol,
                welcome.pid,
                welcome.busy,
                welcome.outdated
            ));
            Ok(())
        }
        Ok(ServerHello::Mismatch(mismatch)) => {
            say(format_args!("DAEMON {}", mismatch.daemon_version));
            note(format_args!(
                "ipc_relay: the daemon speaks protocol {}, this relay's clients {}; not relaying",
                mismatch.protocol, PROTOCOL_VERSION
            ));
            Err(Failure::OtherProtocol)
        }
        Err(why) => {
            note(format_args!("ipc_relay: {why}"));
            Err(Failure::NoDaemon)
        }
    }
}

async fn greet(endpoint: &Path) -> Result<ServerHello, String> {
    let stream = connect(endpoint)
        .await
        .map_err(|error| format!("no daemon at {}: {error}", endpoint.display()))?;
    let mut connection = Framed::new(stream, FrameCodec::new());
    let hello = ClientHello::Hello(Hello {
        protocol: PROTOCOL_VERSION,
        client: ClientKind::Cli,
        version: VERSION.to_owned(),
    });
    let frame = Frame::control(&hello).map_err(|error| error.to_string())?;
    connection
        .send(frame)
        .await
        .map_err(|error| format!("the daemon hung up: {error}"))?;
    match connection.next().await {
        Some(Ok(frame)) => match frame.decode_control::<ServerHello>() {
            Some(Ok(answer)) => Ok(answer),
            _ => Err("the daemon's answer is not a handshake".to_owned()),
        },
        Some(Err(error)) => Err(format!("the daemon hung up: {error}")),
        None => Err("the daemon hung up".to_owned()),
    }
}

/// Connects to the daemon, waiting a moment while every instance of its pipe is taken: the
/// daemon makes the next one only after accepting a connection.
async fn connect(endpoint: &Path) -> io::Result<ipc::Stream> {
    let deadline = Instant::now() + BUSY_WAIT;
    loop {
        match ipc::connect(endpoint).await {
            Err(error) if is_pipe_busy(&error) && Instant::now() < deadline => {
                tokio::time::sleep(BUSY_RETRY).await;
            }
            connected => return connected,
        }
    }
}

fn is_pipe_busy(error: &io::Error) -> bool {
    // ERROR_PIPE_BUSY
    cfg!(windows) && error.raw_os_error() == Some(231)
}

/// In use, or (on Windows) in a range the system keeps for itself.
fn is_port_taken(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::AddrInUse | io::ErrorKind::PermissionDenied
    )
}

async fn serve(listener: TcpListener, endpoint: PathBuf, mut input_ended: oneshot::Receiver<()>) {
    let endpoint = Arc::new(endpoint);
    let (quit, quitting) = watch::channel(false);
    let mut connections = JoinSet::new();
    let mut next = 0u64;
    loop {
        tokio::select! {
            _ = &mut input_ended => break,
            accepted = listener.accept() => match accepted {
                Ok((stream, peer)) => {
                    next += 1;
                    let endpoint = Arc::clone(&endpoint);
                    connections.spawn(relay(next, stream, peer, endpoint, quitting.clone()));
                }
                Err(error) => {
                    note(format_args!("ipc_relay: accept failed: {error}"));
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            },
            Some(_) = connections.join_next(), if !connections.is_empty() => {}
        }
    }
    drop(listener);
    note(format_args!(
        "ipc_relay: input ended; closing {} connection(s)",
        connections.len()
    ));
    let _ = quit.send(true);
    let closed = tokio::time::timeout(QUIT_WAIT, async {
        while connections.join_next().await.is_some() {}
    })
    .await;
    if closed.is_err() {
        note("ipc_relay: some connections did not close in time");
    }
}

#[derive(Default)]
struct Counts {
    to_daemon: AtomicU64,
    to_client: AtomicU64,
}

enum End {
    ClientClosed,
    DaemonClosed,
    ClientError(io::Error),
    DaemonError(io::Error),
    DaemonUnreachable(io::Error),
    RelayExit,
}

impl End {
    fn word(&self) -> &'static str {
        match self {
            Self::ClientClosed => "client_closed",
            Self::DaemonClosed => "daemon_closed",
            Self::ClientError(_) => "client_error",
            Self::DaemonError(_) => "daemon_error",
            Self::DaemonUnreachable(_) => "daemon_unreachable",
            Self::RelayExit => "relay_exit",
        }
    }

    fn detail(&self) -> Option<&io::Error> {
        match self {
            Self::ClientError(error)
            | Self::DaemonError(error)
            | Self::DaemonUnreachable(error) => Some(error),
            Self::ClientClosed | Self::DaemonClosed | Self::RelayExit => None,
        }
    }
}

async fn relay(
    id: u64,
    client: TcpStream,
    peer: SocketAddr,
    endpoint: Arc<PathBuf>,
    mut quitting: watch::Receiver<bool>,
) {
    let started = Instant::now();
    // Only this computer reaches 127.0.0.1; this is a second lock on the same door.
    if !peer.ip().is_loopback() {
        note(format_args!("REFUSED #{id} peer={peer}"));
        return;
    }
    note(format_args!("OPEN #{id} peer={peer}"));
    let _ = client.set_nodelay(true);
    let counts = Counts::default();
    let connected = tokio::select! {
        connected = connect(&endpoint) => connected,
        () = quit_asked(&mut quitting) => {
            report(id, &counts, started, &End::RelayExit);
            return;
        }
    };
    let end = match connected {
        Ok(daemon) => carry(client, daemon, &counts, quitting).await,
        Err(error) => End::DaemonUnreachable(error),
    };
    report(id, &counts, started, &end);
}

fn report(id: u64, counts: &Counts, started: Instant, end: &End) {
    let detail = end
        .detail()
        .map(|error| format!(" detail={}", error.to_string().replace(['\r', '\n'], " ")))
        .unwrap_or_default();
    note(format_args!(
        "CLOSE #{id} to_daemon={} to_client={} secs={:.2} end={}{detail}",
        counts.to_daemon.load(Ordering::Relaxed),
        counts.to_client.load(Ordering::Relaxed),
        started.elapsed().as_secs_f64(),
        end.word()
    ));
}

/// Where a copy stopped: its source ended, or reading or writing failed.
enum Stop {
    Ended,
    Read(io::Error),
    Write(io::Error),
}

/// Carries bytes both ways until either side ends, then closes the other.
async fn carry(
    client: TcpStream,
    daemon: ipc::Stream,
    counts: &Counts,
    mut quitting: watch::Receiver<bool>,
) -> End {
    let (mut from_client, mut to_client) = client.into_split();
    let (mut from_daemon, mut to_daemon) = tokio::io::split(daemon);
    let end = tokio::select! {
        stop = copy(&mut from_client, &mut to_daemon, &counts.to_daemon) => match stop {
            Stop::Ended => End::ClientClosed,
            Stop::Read(error) => End::ClientError(error),
            Stop::Write(error) => End::DaemonError(error),
        },
        stop = copy(&mut from_daemon, &mut to_client, &counts.to_client) => match stop {
            Stop::Ended => End::DaemonClosed,
            Stop::Read(error) => End::DaemonError(error),
            Stop::Write(error) => End::ClientError(error),
        },
        () = quit_asked(&mut quitting) => End::RelayExit,
    };
    drop((from_daemon, to_daemon));
    // Everything read from the daemon has been written: the client sees its end after it.
    let _ = to_client.shutdown().await;
    if matches!(end, End::DaemonClosed) {
        linger(&mut from_client, &mut quitting).await;
    }
    end
}

/// Lets the client close first, so that closing never resets the connection under data it
/// has not read yet.
async fn linger(from_client: &mut OwnedReadHalf, quitting: &mut watch::Receiver<bool>) {
    let mut buffer = vec![0u8; CHUNK];
    let drained =
        async { while matches!(from_client.read(&mut buffer).await, Ok(count) if count > 0) {} };
    tokio::select! {
        _ = tokio::time::timeout(LINGER, drained) => {}
        () = quit_asked(quitting) => {}
    }
}

/// Once standard input has ended, or the relay is going away.
async fn quit_asked(quitting: &mut watch::Receiver<bool>) {
    let _ = quitting.wait_for(|quit| *quit).await;
}

async fn copy<R, W>(from: &mut R, to: &mut W, count: &AtomicU64) -> Stop
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    let mut buffer = vec![0u8; CHUNK];
    loop {
        let read = match from.read(&mut buffer).await {
            Ok(0) => return Stop::Ended,
            Ok(read) => read,
            // How a Windows pipe reports that the daemon closed its end.
            Err(error) if error.kind() == io::ErrorKind::BrokenPipe => return Stop::Ended,
            Err(error) => return Stop::Read(error),
        };
        if let Err(error) = to.write_all(&buffer[..read]).await {
            return Stop::Write(error);
        }
        count.fetch_add(read as u64, Ordering::Relaxed);
    }
}
