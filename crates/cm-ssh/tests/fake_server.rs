//! Connections, sign-in, commands, terminals, forwards and the pool against the in-process
//! test server (`cm_ssh::test_server`) on loopback TCP.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::Duration;

use bytes::Bytes;
use cm_ssh::{
    ConnectOptions, Connection, Credentials, Error, ExecRequest, Exit, HostKey, HostKeyCheck, Pool,
    PoolOptions, ProcessEvent, Pty, Route,
};
use secrecy::SecretString;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use cm_ssh::test_server::{FakeServer, PASSWORD};

fn host_key(server: &FakeServer) -> HostKey {
    server.host_key.clone()
}

fn route(server: &FakeServer, credentials: Credentials, check: HostKeyCheck) -> Route {
    server.route(credentials, check)
}

fn key_route(server: &FakeServer) -> Route {
    server.key_route()
}

async fn connect(server: &FakeServer) -> Connection {
    Connection::open(&key_route(server), &ConnectOptions::default())
        .await
        .unwrap()
        .0
}

fn exec(command: &str) -> ExecRequest {
    ExecRequest {
        command: command.into(),
        stdin: None,
        timeout: Duration::from_secs(10),
        max_output: 1024,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn signs_in_with_a_key_and_reports_the_server() {
    let server = FakeServer::start().await.unwrap();
    let (connection, info) = Connection::open(&key_route(&server), &ConnectOptions::default())
        .await
        .unwrap();
    assert_eq!(info.host_key, host_key(&server));
    assert!(info.server_version.starts_with("SSH-2.0-"));
    // `SSH-2.0-russh_…` does not say; the probe command's answer is no POSIX shell's
    // `Windows_NT`.
    assert_eq!(
        (info.platform, connection.platform()),
        (cm_ssh::Platform::Unix, cm_ssh::Platform::Unix)
    );
    // russh's server lacks aes128-gcm; OpenSSH picks our first choice.
    assert!(
        connection.cipher().contains("-gcm@openssh.com"),
        "{}",
        connection.cipher()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn rsa_keys_sign_with_sha2_when_the_server_takes_it() {
    let keypair =
        russh::keys::ssh_key::private::RsaKeypair::random(&mut russh::keys::key::safe_rng(), 2048)
            .unwrap();
    let key = cm_ssh::PrivateKey::from(keypair);
    let server = FakeServer::start_with_client_key(key).await.unwrap();
    Connection::open(&key_route(&server), &ConnectOptions::default())
        .await
        .unwrap();
    assert_eq!(*server.state.signatures.lock().unwrap(), ["rsa-sha2-512"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn password_falls_back_to_keyboard_interactive() {
    let server = FakeServer::start().await.unwrap();
    let check = HostKeyCheck::Expect(host_key(&server));
    let good = route(
        &server,
        Credentials::Password(SecretString::from(PASSWORD)),
        check.clone(),
    );
    Connection::open(&good, &ConnectOptions::default())
        .await
        .unwrap();
    assert_eq!(server.state.keyboard_interactive.load(Ordering::SeqCst), 1);
    let bad = route(
        &server,
        Credentials::Password(SecretString::from("nope")),
        check,
    );
    let error = Connection::open(&bad, &ConnectOptions::default())
        .await
        .unwrap_err();
    assert!(
        matches!(error, Error::AuthFailed { ref user } if user == "zoe"),
        "{error:?}"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn host_key_problems_stop_before_any_credential_is_sent() {
    let server = FakeServer::start().await.unwrap();
    let password = || Credentials::Password(SecretString::from(PASSWORD));
    let error = Connection::open(
        &route(&server, password(), HostKeyCheck::Unknown),
        &ConnectOptions::default(),
    )
    .await
    .unwrap_err();
    assert!(
        matches!(error, Error::HostKeyUnknown { ref presented } if *presented == host_key(&server))
    );
    let other =
        HostKey::parse_openssh(&cm_ssh::public_key_line(&cm_ssh::generate_ed25519(), "")).unwrap();
    let error = Connection::open(
        &route(&server, password(), HostKeyCheck::Expect(other)),
        &ConnectOptions::default(),
    )
    .await
    .unwrap_err();
    assert!(matches!(error, Error::HostKeyChanged { .. }));
    assert_eq!(server.state.auth_attempts.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn connect_and_handshake_time_out() {
    let silent = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = silent.local_addr().unwrap().port();
    let options = ConnectOptions {
        handshake_timeout: Duration::from_millis(200),
        ..ConnectOptions::default()
    };
    let server = FakeServer::start().await.unwrap();
    let mut route = key_route(&server);
    route.hops[0].port = port;
    let error = Connection::open(&route, &options).await.unwrap_err();
    assert!(
        matches!(error, Error::Timeout { stage: "handshake" }),
        "{error:?}"
    );
    drop(silent);
}

#[tokio::test(flavor = "multi_thread")]
async fn commands_return_output_exit_codes_and_time_out() {
    let server = FakeServer::start().await.unwrap();
    let connection = connect(&server).await;
    let output = connection
        .exec(ExecRequest {
            stdin: Some(Bytes::from_static(b"hello")),
            ..exec("echo")
        })
        .await
        .unwrap();
    assert_eq!(
        (output.stdout.as_slice(), output.exit.clone()),
        (&b"hello"[..], Exit::Code(0))
    );
    let failed = connection.exec(exec("exit 7")).await.unwrap();
    assert_eq!(failed.exit, Exit::Code(7));
    assert_eq!(failed.stderr, b"failing\n");
    let big = connection.exec(exec("spam 100000")).await.unwrap();
    assert_eq!(big.stdout.len(), 1024);
    assert_eq!(big.stdout_omitted, 100_000 - 1024);
    let killed = connection.exec(exec("signal")).await.unwrap();
    assert_eq!(killed.exit, Exit::Signal("TERM".into()));
    let error = connection
        .exec(ExecRequest {
            timeout: Duration::from_millis(100),
            ..exec("hang")
        })
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Timeout { stage: "command" }));
}

#[tokio::test(flavor = "multi_thread")]
async fn terminals_stream_input_output_and_resizes() {
    let server = FakeServer::start().await.unwrap();
    let connection = connect(&server).await;
    let mut shell = connection
        .shell(Pty {
            term: "xterm-256color".into(),
            cols: 80,
            rows: 24,
        })
        .await
        .unwrap();
    shell
        .input
        .write(Bytes::from_static(b"ping"))
        .await
        .unwrap();
    shell.input.resize(100, 30).await.unwrap();
    shell.input.eof().await.unwrap();
    let mut stdout = Vec::new();
    let mut exit = None;
    while let Some(event) = shell.output.recv().await {
        match event {
            ProcessEvent::Stdout(data) => stdout.extend_from_slice(&data),
            ProcessEvent::Stderr(_) => {}
            ProcessEvent::Exit(code) => exit = Some(code),
        }
    }
    assert_eq!(
        String::from_utf8_lossy(&stdout),
        "shell xterm-256color 80x24\nping"
    );
    assert_eq!(exit, Some(Exit::Code(0)));
    assert_eq!(*server.state.resizes.lock().unwrap(), [(100, 30)]);
    assert_eq!(connection.open_channels(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn forwards_tcp_through_the_server() {
    let server = FakeServer::start().await.unwrap();
    let connection = connect(&server).await;
    let mut stream = connection
        .direct_tcpip("127.0.0.1", server.echo_port)
        .await
        .unwrap();
    assert_eq!(connection.open_channels(), 1);
    stream.write_all(b"through the tunnel").await.unwrap();
    stream.shutdown().await.unwrap();
    let mut echoed = Vec::new();
    stream.read_to_end(&mut echoed).await.unwrap();
    assert_eq!(echoed, b"through the tunnel");
    drop(stream);
    assert_eq!(connection.open_channels(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn jump_hosts_tunnel_to_the_destination() {
    let jump = FakeServer::start().await.unwrap();
    let destination = FakeServer::start().await.unwrap();
    let mut route = key_route(&jump);
    route.hops.extend(key_route(&destination).hops);
    let (connection, info) = Connection::open(&route, &ConnectOptions::default())
        .await
        .unwrap();
    assert_eq!(info.host_key, host_key(&destination));
    assert_eq!(
        connection.exec(exec("exit 3")).await.unwrap().exit,
        Exit::Code(3)
    );
    assert_eq!(jump.state.tunnels.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn pool_reuses_spreads_and_forgets() {
    let server = FakeServer::start().await.unwrap();
    let pool = Pool::new(PoolOptions {
        max_channels: 2,
        max_connections: 3,
        ..PoolOptions::default()
    });
    let route = |_| async { Ok(key_route(&server)) };
    let first = pool.get("s", route).await.unwrap();
    let again = pool.get("s", route).await.unwrap();
    assert_eq!(pool.connections("s"), 1, "an idle connection is reused");
    // Fill the first connection's channels: the next caller gets a new connection.
    let hold_a = first.spawn("hang", None).await.unwrap();
    let hold_b = again.spawn("hang", None).await.unwrap();
    let third = pool.get("s", route).await.unwrap();
    assert_eq!(pool.connections("s"), 2);
    assert_eq!(third.open_channels(), 0);
    let many = pool.get_many("s", 3, route).await.unwrap();
    assert_eq!(many.len(), 3);
    assert_eq!(pool.connections("s"), 3);
    assert_eq!(server.state.connections.load(Ordering::SeqCst), 3);
    drop((hold_a, hold_b));
    pool.forget("s");
    assert_eq!(pool.connections("s"), 0);
    tokio::time::timeout(Duration::from_secs(5), async {
        while !first.is_closed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .expect("forget closes the connections");
}

#[tokio::test(flavor = "multi_thread")]
async fn pool_replaces_a_dead_connection() {
    let server = FakeServer::start().await.unwrap();
    let pool = Pool::new(PoolOptions::default());
    let route = |_| async { Ok(key_route(&server)) };
    let first = pool.get("s", route).await.unwrap();
    first.disconnect().await;
    tokio::time::timeout(Duration::from_secs(5), async {
        while !first.is_closed() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    let second = pool.get("s", route).await.unwrap();
    assert!(!second.is_closed());
    assert_eq!(
        second.exec(exec("exit 0")).await.unwrap().exit,
        Exit::Code(0)
    );
    assert_eq!(pool.connections("s"), 1);
}

/// Two servers standing for the old and the new way to one: the key is forgotten once the old way
/// was read, before anything is connected.
struct Change {
    pool: Pool,
    old: Route,
    new: Route,
    /// What each time the way was asked for heard.
    asked: Mutex<Vec<bool>>,
}

impl Change {
    fn new(old: Route, new: Route) -> Self {
        Self {
            pool: Pool::new(PoolOptions::default()),
            old,
            new,
            asked: Mutex::default(),
        }
    }

    async fn route(&self, is_again: bool) -> Result<Route, Error> {
        let mut asked = self.asked.lock().unwrap();
        asked.push(is_again);
        if asked.len() == 1 {
            self.pool.forget("s");
            return Ok(self.old.clone());
        }
        Ok(self.new.clone())
    }
}

/// How many of `count` tunnels opened over `connections` went through `server`.
async fn tunnels_through(server: &FakeServer, connections: &[Connection]) -> usize {
    for connection in connections {
        connection
            .direct_tcpip("127.0.0.1", server.echo_port)
            .await
            .unwrap();
    }
    server.state.tunnels.load(Ordering::SeqCst)
}

#[tokio::test(flavor = "multi_thread")]
async fn pool_connects_again_when_its_key_is_forgotten_meanwhile() {
    let (old, new) = (
        FakeServer::start().await.unwrap(),
        FakeServer::start().await.unwrap(),
    );
    let change = Change::new(key_route(&old), key_route(&new));
    // The second one waits for the first to open a connection.
    let (first, second) = tokio::join!(
        change.pool.get("s", |is_again| change.route(is_again)),
        change.pool.get("s", |is_again| change.route(is_again)),
    );
    let connections = [first.unwrap(), second.unwrap()];
    assert_eq!(tunnels_through(&new, &connections).await, 2);
    assert_eq!(change.pool.connections("s"), 1, "one, shared");
    assert_eq!(new.state.connections.load(Ordering::SeqCst), 1);

    let change = Change::new(key_route(&old), key_route(&new));
    let many = change
        .pool
        .get_many("s", 2, |is_again| change.route(is_again))
        .await
        .unwrap();
    assert_eq!(many.len(), 2);
    assert_eq!(tunnels_through(&new, &many).await, 4);
    assert_eq!(change.pool.connections("s"), 2);
    assert_eq!(*change.asked.lock().unwrap(), [false, true]);
    assert_eq!(old.state.tunnels.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_failure_on_the_way_a_key_was_forgotten_for_is_not_the_answer() {
    let server = FakeServer::start().await.unwrap();
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let mut gone = key_route(&server);
    gone.hops[0].port = closed.local_addr().unwrap().port();
    drop(closed);
    let change = Change::new(gone.clone(), key_route(&server));
    let connection = change
        .pool
        .get("s", |is_again| change.route(is_again))
        .await
        .unwrap();
    assert!(!connection.is_closed());
    // Nothing changed meanwhile: it is.
    let error = change
        .pool
        .get("other", |_| async { Ok(gone.clone()) })
        .await
        .unwrap_err();
    assert!(matches!(error, Error::Connect { .. }), "{error:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn whoever_waits_while_a_key_is_forgotten_hears_of_it() {
    let server = &FakeServer::start().await.unwrap();
    let pool = &Pool::new(PoolOptions::default());
    let first = pool.get("s", |is_again| async move {
        if is_again {
            return Err(Error::Closed);
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        pool.forget("s");
        Ok(key_route(server))
    });
    let heard = &Mutex::new(Vec::new());
    let waiting = pool.get("s", |is_again| async move {
        heard.lock().unwrap().push(is_again);
        Ok(key_route(server))
    });
    let (first, waiting) = tokio::join!(first, waiting);
    assert!(matches!(first.unwrap_err(), Error::Closed));
    assert!(!waiting.unwrap().is_closed());
    assert_eq!(*heard.lock().unwrap(), [true]);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_key_forgotten_every_time_ends_with_an_error() {
    let server = FakeServer::start().await.unwrap();
    let pool = Pool::new(PoolOptions::default());
    let route = |_| async {
        pool.forget("s");
        Ok(key_route(&server))
    };
    let error = pool.get("s", route).await.unwrap_err();
    assert!(matches!(error, Error::Closed), "{error:?}");
    let error = pool.get_many("s", 2, route).await.unwrap_err();
    assert!(matches!(error, Error::Closed), "{error:?}");
    assert_eq!(pool.connections("s"), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn installs_a_public_key_only_once() {
    let server = FakeServer::start().await.unwrap();
    let connection = connect(&server).await;
    let line = cm_ssh::public_key_line(&cm_ssh::generate_ed25519(), "claude-manager");
    cm_ssh::install_public_key(&connection, &line)
        .await
        .unwrap();
    let scripts = server.state.scripts.lock().unwrap().clone();
    assert_eq!(scripts.len(), 1);
    assert!(
        !scripts[0].0.contains(&line),
        "the key never appears in the command"
    );
    assert_eq!(scripts[0].1, format!("{line}\n").into_bytes());
    assert!(
        cm_ssh::install_public_key(&connection, "not a key")
            .await
            .is_err()
    );
    assert!(
        cm_ssh::install_public_key(&connection, &format!("{line}\nssh-ed25519 AAAA"))
            .await
            .is_err()
    );
}
