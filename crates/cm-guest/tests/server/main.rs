//! `GuestClient` against an in-process russh server (`fake_guest`) over
//! `tokio::io::duplex`.

#![allow(clippy::unwrap_used)]
// The fake guest runs scripts with the local /bin/sh; the test holds nothing to leak.
#![allow(clippy::disallowed_methods)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use cm_guest::keys::generate_ed25519;
use cm_guest::{
    ExitStatus, GuestAuth, GuestClient, GuestError, Pty, RunOpts, Session, SessionEvent,
    SessionRequest, Signal,
};
use russh::keys::PrivateKey;
use russh::server;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use self::fake_guest::{FakeGuest, Recorded};

mod fake_guest;

struct Fixture {
    client: GuestClient,
    recorded: Arc<Mutex<Recorded>>,
    /// Relays bytes between client and server; aborting it cuts the "cable".
    link: tokio::task::JoinHandle<()>,
    /// The guest's side of the connection, for requests the guest itself starts.
    server: server::Handle,
}

struct Keys {
    host: PrivateKey,
    client: PrivateKey,
}

fn keys() -> Keys {
    Keys {
        host: generate_ed25519("test-host").unwrap(),
        client: generate_ed25519("test-client").unwrap(),
    }
}

async fn start(keys: &Keys, auth: GuestAuth) -> Result<Fixture, GuestError> {
    let (client_io, mut client_side) = tokio::io::duplex(1 << 16);
    let (mut server_side, server_io) = tokio::io::duplex(1 << 16);
    let link = tokio::spawn(async move {
        let _ = tokio::io::copy_bidirectional(&mut client_side, &mut server_side).await;
    });
    let recorded = Arc::new(Mutex::new(Recorded::default()));
    let handler = FakeGuest::new(keys.client.public_key().clone(), Arc::clone(&recorded));
    let config = Arc::new(server::Config {
        keys: vec![keys.host.clone()],
        auth_rejection_time: Duration::ZERO,
        auth_rejection_time_initial: Some(Duration::ZERO),
        inactivity_timeout: None,
        ..server::Config::default()
    });
    let (server_handle, server_ready) = tokio::sync::oneshot::channel();
    tokio::spawn(async move {
        if let Ok(session) = server::run_stream(config, server_io, handler).await {
            let _ = server_handle.send(session.handle());
            let _ = session.await;
        }
    });
    let client = GuestClient::connect(client_io, &auth).await?;
    let server = server_ready.await.expect("the server session started");
    Ok(Fixture {
        client,
        recorded,
        link,
        server,
    })
}

fn auth_for(keys: &Keys) -> GuestAuth {
    GuestAuth {
        user: "zoe".into(),
        client_key: keys.client.clone(),
        host_key: keys.host.public_key().clone(),
    }
}

async fn connected() -> Fixture {
    let keys = keys();
    let auth = auth_for(&keys);
    start(&keys, auth).await.unwrap()
}

fn request(argv: &[&str], pty: bool) -> SessionRequest {
    SessionRequest {
        cwd: "/Users/me/my project".into(),
        argv: argv.iter().map(|argument| (*argument).to_owned()).collect(),
        pty: pty.then(|| Pty {
            term: "xterm-256color".into(),
            cols: 120,
            rows: 40,
        }),
        env: vec![("COLORTERM".into(), "truecolor".into())],
    }
}

async fn collect(mut session: Session) -> (Vec<u8>, Vec<u8>, Vec<url::Url>, ExitStatus) {
    let (mut stdout, mut stderr, mut urls) = (Vec::new(), Vec::new(), Vec::new());
    while let Some(event) = session.events.recv().await {
        match event {
            SessionEvent::Stdout(bytes) => stdout.extend_from_slice(&bytes),
            SessionEvent::Stderr(bytes) => stderr.extend_from_slice(&bytes),
            SessionEvent::OpenUrl(url) => urls.push(url),
            SessionEvent::Clipboard(write) => panic!("unexpected clipboard write: {write:?}"),
            SessionEvent::Exit(status) => return (stdout, stderr, urls, status),
            SessionEvent::Eof => {}
        }
    }
    panic!("session ended without an exit event");
}

#[tokio::test]
async fn output_eof_keeps_input_open_and_flushes_pending_terminal_bytes() {
    let fixture = connected().await;
    for pty in [false, true] {
        let payload = "request\x1b]7701;";
        let mut session = fixture
            .client
            .session(request(&["half-close", payload], pty))
            .await
            .unwrap();
        let mut output = Vec::new();
        loop {
            let event = tokio::time::timeout(Duration::from_secs(2), session.events.recv())
                .await
                .expect("output EOF must arrive before input ends")
                .unwrap();
            match event {
                SessionEvent::Stdout(bytes) => output.extend_from_slice(&bytes),
                SessionEvent::Eof => break,
                event => panic!("unexpected event before output EOF: {event:?}"),
            }
        }
        assert_eq!(output, payload.as_bytes());
        session
            .input
            .write(b"final response".to_vec())
            .await
            .unwrap();
        session.input.eof().await.unwrap();
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(2), session.events.recv())
                .await
                .unwrap(),
            Some(SessionEvent::Exit(ExitStatus::Code(0)))
        );
        assert_eq!(session.events.recv().await, None);
    }
}

#[tokio::test]
async fn rejects_a_guest_with_another_host_key() {
    let keys = keys();
    let mut auth = auth_for(&keys);
    auth.host_key = generate_ed25519("impostor").unwrap().public_key().clone();
    assert!(matches!(
        start(&keys, auth).await,
        Err(GuestError::HostKeyMismatch)
    ));
}

#[tokio::test]
async fn reports_a_rejected_client_key() {
    let keys = keys();
    let mut auth = auth_for(&keys);
    auth.client_key = generate_ed25519("stranger").unwrap();
    assert!(matches!(
        start(&keys, auth).await,
        Err(GuestError::AuthRejected)
    ));
}

#[tokio::test]
async fn runs_scripts_with_separate_streams_and_status() {
    let fixture = connected().await;
    let output = fixture
        .client
        .run("echo out; echo err >&2; exit 3", RunOpts::default())
        .await
        .unwrap();
    assert_eq!(output.stdout_text(), "out\n");
    assert_eq!(output.stderr_text(), "err\n");
    assert_eq!(output.status, ExitStatus::Code(3));

    let output = fixture
        .client
        .run("echo root", RunOpts::sudo())
        .await
        .unwrap();
    assert!(output.status.is_success());
    assert_eq!(
        fixture.recorded.lock().unwrap().commands,
        ["sh -s", "sudo -n sh -s"]
    );
}

#[tokio::test]
async fn streams_script_lines_as_they_arrive() {
    let fixture = connected().await;
    let lines = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&lines);
    let opts = RunOpts {
        on_line: Some(Box::new(move |_, line| {
            sink.lock().unwrap().push(line.to_owned())
        })),
        ..RunOpts::default()
    };
    fixture
        .client
        .run("printf 'a\\nb\\nc'", opts)
        .await
        .unwrap();
    assert_eq!(*lines.lock().unwrap(), ["a", "b", "c"]);
}

#[tokio::test]
async fn times_out_slow_scripts() {
    let fixture = connected().await;
    let opts = RunOpts {
        timeout: Duration::from_millis(200),
        ..RunOpts::default()
    };
    let result = fixture.client.run("sleep 5", opts).await;
    assert!(matches!(result, Err(GuestError::Timeout { .. })));
}

#[tokio::test]
async fn a_dropped_run_ended_on_drop_is_killed_in_the_guest() {
    let fixture = connected().await;
    let run = fixture.client.run_with_input_ended_on_drop(
        "follow",
        bytes::Bytes::new(),
        RunOpts::default(),
    );
    let cut = tokio::time::timeout(Duration::from_millis(200), run).await;
    assert!(cut.is_err(), "the command was still running");
    for _ in 0..200 {
        if !fixture.recorded.lock().unwrap().signals.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_eq!(fixture.recorded.lock().unwrap().signals, ["KILL"]);
}

#[tokio::test]
async fn exec_sessions_keep_stdout_and_stderr_apart() {
    let fixture = connected().await;
    let session = fixture
        .client
        .session(request(&["emit", "hello"], false))
        .await
        .unwrap();
    let (stdout, stderr, urls, status) = collect(session).await;
    assert_eq!(stdout, b"hello");
    assert_eq!(stderr, b"warning\n");
    assert!(urls.is_empty());
    assert_eq!(status, ExitStatus::Code(0));
    let command = fixture.recorded.lock().unwrap().commands[0].clone();
    assert!(command.starts_with("exec '/usr/local/libexec/cm/session' '-e' 'COLORTERM=truecolor' '--' '/Users/me/my project'"));
    assert!(fixture.recorded.lock().unwrap().ptys.is_empty());
}

#[tokio::test]
async fn reports_codes_signals_and_lost_sessions() {
    let fixture = connected().await;
    let (.., status) = collect(
        fixture
            .client
            .session(request(&["exit", "7"], false))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, ExitStatus::Code(7));
    let (.., status) = collect(
        fixture
            .client
            .session(request(&["signal"], false))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(
        status,
        ExitStatus::Signal {
            name: "TERM".into(),
            core_dumped: false
        }
    );
    let (.., status) = collect(
        fixture
            .client
            .session(request(&["lost"], false))
            .await
            .unwrap(),
    )
    .await;
    assert_eq!(status, ExitStatus::Lost);
}

#[tokio::test]
async fn forwards_stdin_until_eof() {
    let fixture = connected().await;
    let session = fixture
        .client
        .session(request(&["cat"], false))
        .await
        .unwrap();
    session.input.write(&b"ping "[..]).await.unwrap();
    session.input.write(&b"pong"[..]).await.unwrap();
    session.input.eof().await.unwrap();
    let (stdout, _, _, status) = collect(session).await;
    assert_eq!(stdout, b"ping pong");
    assert_eq!(status, ExitStatus::Code(0));
}

#[tokio::test]
async fn delivers_signals_in_exec_mode() {
    let fixture = connected().await;
    let session = fixture
        .client
        .session(request(&["wait"], false))
        .await
        .unwrap();
    session.input.signal(Signal::INT).await.unwrap();
    let (.., status) = collect(session).await;
    assert_eq!(
        status,
        ExitStatus::Signal {
            name: "INT".into(),
            core_dumped: true
        }
    );
    assert_eq!(fixture.recorded.lock().unwrap().signals, ["INT"]);
}

#[tokio::test]
async fn pty_sessions_request_a_utf8_terminal_and_follow_resizes() {
    let fixture = connected().await;
    let session = fixture
        .client
        .session(request(&["resize"], true))
        .await
        .unwrap();
    session.input.resize(100, 30).await.unwrap();
    let (stdout, ..) = collect(session).await;
    assert_eq!(stdout, b"resized 100x30");
    let recorded = fixture.recorded.lock().unwrap();
    let (term, cols, rows, modes) = &recorded.ptys[0];
    assert_eq!((term.as_str(), *cols, *rows), ("xterm-256color", 120, 40));
    assert!(modes.contains(&(russh::Pty::VERASE, 127)));
    assert!(modes.contains(&(russh::Pty::IUTF8, 1)));
    assert_eq!(recorded.window_changes, [(100, 30)]);
    assert!(recorded.commands[0].contains("'-t' '"));
}

#[tokio::test]
async fn intercepts_login_links_in_pty_output() {
    let fixture = connected().await;
    let session = fixture
        .client
        .session(request(&["osc", "https://claude.ai/oauth?code=1"], true))
        .await
        .unwrap();
    let (stdout, _, urls, _) = collect(session).await;
    assert_eq!(stdout, b"beforeafter");
    assert_eq!(urls.len(), 1);
    assert_eq!(urls[0].as_str(), "https://claude.ai/oauth?code=1");

    let session = fixture
        .client
        .session(request(&["osc", "https://claude.ai/", "forged"], true))
        .await
        .unwrap();
    let (stdout, _, urls, _) = collect(session).await;
    assert_eq!(stdout, b"beforeafter");
    assert!(urls.is_empty());
}

#[tokio::test]
async fn picks_clipboard_writes_out_of_pty_output() {
    let fixture = connected().await;
    let sequence = "\x1b]52;c;6KSH6KO9\x07";
    let mut session = fixture
        .client
        .session(request(&["emit", &format!("a{sequence}b")], true))
        .await
        .unwrap();
    let (mut stdout, mut writes) = (Vec::new(), Vec::new());
    while let Some(event) = session.events.recv().await {
        match event {
            SessionEvent::Stdout(bytes) => stdout.extend_from_slice(&bytes),
            SessionEvent::Clipboard(write) => writes.push(write),
            SessionEvent::Exit(_) => break,
            SessionEvent::Stderr(_) | SessionEvent::OpenUrl(_) | SessionEvent::Eof => {}
        }
    }
    assert_eq!(stdout, b"ab");
    assert_eq!(writes.len(), 1);
    assert_eq!(writes[0].text, "複製");
    assert_eq!(writes[0].raw, sequence.as_bytes());

    // Without a terminal nothing is picked out.
    let session = fixture
        .client
        .session(request(&["emit", sequence], false))
        .await
        .unwrap();
    let (stdout, ..) = collect(session).await;
    assert_eq!(stdout, sequence.as_bytes());
}

#[tokio::test]
async fn exec_sessions_pass_osc_bytes_through() {
    let fixture = connected().await;
    // Without a PTY there is no token and nothing is intercepted.
    let session = fixture
        .client
        .session(request(&["emit", "\x1b]7701;x\x07"], false))
        .await
        .unwrap();
    let (stdout, ..) = collect(session).await;
    assert_eq!(stdout, b"\x1b]7701;x\x07");
}

#[tokio::test]
async fn tunnels_to_guest_localhost() {
    let fixture = connected().await;
    let mut stream = fixture.client.open_tcp(54545).await.unwrap();
    stream.write_all(b"hi").await.unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).await.unwrap();
    assert_eq!(reply, b"echo:hi");
    assert_eq!(
        fixture.recorded.lock().unwrap().tcpip,
        [("localhost".to_owned(), 54545)]
    );
}

#[tokio::test]
async fn tunnels_to_fixed_ipv4_loopback() {
    let fixture = connected().await;
    let mut stream = fixture.client.open_ipv4_loopback(54545).await.unwrap();
    stream.write_all(b"fixed-loopback").await.unwrap();
    let mut reply = Vec::new();
    stream.read_to_end(&mut reply).await.unwrap();
    assert_eq!(reply, b"echo:fixed-loopback");
    assert_eq!(
        fixture.recorded.lock().unwrap().tcpip,
        [("127.0.0.1".to_owned(), 54545)]
    );
}

#[tokio::test]
async fn ipv4_loopback_rejects_zero_port_before_ssh() {
    let fixture = connected().await;
    assert!(matches!(
        fixture.client.open_ipv4_loopback(0).await,
        Err(GuestError::Invalid {
            what: "TCP port",
            ..
        })
    ));
    assert!(fixture.recorded.lock().unwrap().tcpip.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bulk_traffic_both_ways_does_not_stall_the_connection() {
    const TOTAL: usize = 16 << 20;
    let fixture = connected().await;
    let session = fixture
        .client
        .session(request(&["cat"], false))
        .await
        .unwrap();
    let input = session.input.clone();
    let writing = tokio::spawn(async move {
        let chunk = vec![0x5a; 32 << 10];
        for _ in 0..TOTAL / chunk.len() {
            input.write(chunk.clone()).await.unwrap();
        }
        input.eof().await.unwrap();
    });
    let (stdout, _, _, status) = tokio::time::timeout(Duration::from_secs(30), collect(session))
        .await
        .expect("the echo finishes while both directions are busy");
    writing.await.unwrap();
    assert_eq!(stdout.len(), TOTAL);
    assert_eq!(status, ExitStatus::Code(0));
    let after = tokio::time::timeout(
        Duration::from_secs(5),
        fixture.client.run("echo still here", RunOpts::default()),
    )
    .await
    .expect("other sessions still open")
    .unwrap();
    assert_eq!(after.stdout, b"still here\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_session_nobody_reads_does_not_hold_up_the_others() {
    const TOTAL: usize = 8 << 20;
    let fixture = connected().await;
    let session = fixture
        .client
        .session(request(&["cat"], false))
        .await
        .unwrap();
    let input = session.input.clone();
    let writing = tokio::spawn(async move {
        let chunk = vec![0x5a; 32 << 10];
        for _ in 0..TOTAL / chunk.len() {
            input.write(chunk.clone()).await.unwrap();
        }
        input.eof().await.unwrap();
    });
    // Nothing reads the echo yet; the guest must hold it back on that channel alone.
    tokio::time::sleep(Duration::from_millis(500)).await;
    let other = tokio::time::timeout(
        Duration::from_secs(5),
        fixture.client.run("echo other", RunOpts::default()),
    )
    .await
    .expect("another session answers while the first one is unread")
    .unwrap();
    assert_eq!(other.stdout, b"other\n");
    let (stdout, _, _, status) = tokio::time::timeout(Duration::from_secs(30), collect(session))
        .await
        .expect("the held-back output arrives once it is read");
    writing.await.unwrap();
    assert_eq!(stdout.len(), TOTAL);
    assert!(stdout.iter().all(|&byte| byte == 0x5a));
    assert_eq!(status, ExitStatus::Code(0));
}

#[tokio::test]
async fn a_session_we_close_ends_for_its_reader() {
    let fixture = connected().await;
    let session = fixture
        .client
        .session(request(&["wait"], false))
        .await
        .unwrap();
    session.input.close().await.unwrap();
    let (.., status) = tokio::time::timeout(Duration::from_secs(5), collect(session))
        .await
        .expect("the guest's reply to our close ends the session");
    assert_eq!(status, ExitStatus::Lost);
}

#[tokio::test]
async fn a_session_the_guest_refuses_is_closed() {
    let fixture = connected().await;
    for (index, pty) in [false, true].into_iter().enumerate() {
        let refused = fixture.client.session(request(&["refuse"], pty)).await;
        let refused = refused.map(|_| ()).unwrap_err();
        assert!(
            matches!(refused, GuestError::Refused("exec")),
            "{refused:?}"
        );
        // One left open would take one of the connection's few sessions until it ends.
        let closed = || fixture.recorded.lock().unwrap().closed;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        while closed() <= index {
            assert!(tokio::time::Instant::now() < deadline, "it stays open");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn output_waiting_to_be_read_survives_the_connection_ending() {
    const TOTAL: usize = 1 << 20;
    let fixture = connected().await;
    let session = fixture
        .client
        .session(request(&["cat"], false))
        .await
        .unwrap();
    // Small packets, so more of them arrive than the queues hold.
    let chunk = vec![0x5a; 1 << 10];
    for _ in 0..TOTAL / chunk.len() {
        session.input.write(chunk.clone()).await.unwrap();
    }
    session.input.eof().await.unwrap();
    tokio::time::sleep(Duration::from_secs(1)).await;
    fixture.link.abort();
    tokio::time::timeout(Duration::from_secs(5), fixture.client.closed())
        .await
        .expect("the connection ends");
    let (stdout, _, _, status) = tokio::time::timeout(Duration::from_secs(10), collect(session))
        .await
        .expect("the output already received is handed over");
    assert_eq!(stdout.len(), TOTAL);
    assert_eq!(status, ExitStatus::Code(0));
}

#[tokio::test]
async fn notices_when_the_guest_goes_away() {
    let fixture = connected().await;
    fixture.link.abort();
    let reason = tokio::time::timeout(Duration::from_secs(5), fixture.client.closed())
        .await
        .expect("closed() resolves");
    assert!(
        matches!(reason, cm_guest::DisconnectReason::Failed(_)),
        "{reason:?}"
    );
    assert!(
        fixture
            .client
            .run("true", RunOpts::default())
            .await
            .is_err()
    );
}

#[tokio::test]
async fn polite_disconnect_is_seen_as_closed() {
    let fixture = connected().await;
    fixture.client.disconnect().await.unwrap();
    tokio::time::timeout(Duration::from_secs(5), fixture.client.closed())
        .await
        .expect("closed() resolves");
}

#[tokio::test]
async fn refuses_every_channel_the_guest_opens() {
    let fixture = connected().await;
    let server = &fixture.server;
    let attempts = [
        ("session", server.channel_open_session().await.map(drop)),
        (
            "direct-tcpip",
            server
                .channel_open_direct_tcpip("127.0.0.1", 22, "10.98.0.2", 4000)
                .await
                .map(drop),
        ),
        (
            "forwarded-tcpip",
            server
                .channel_open_forwarded_tcpip("127.0.0.1", 8080, "10.98.0.2", 4001)
                .await
                .map(drop),
        ),
        (
            "x11",
            server.channel_open_x11("10.98.0.2", 6000).await.map(drop),
        ),
        ("agent", server.channel_open_agent().await.map(drop)),
        (
            "direct-streamlocal",
            server
                .channel_open_direct_streamlocal("/var/run/docker.sock")
                .await
                .map(drop),
        ),
        (
            "forwarded-streamlocal",
            server
                .channel_open_forwarded_streamlocal("/tmp/x.sock")
                .await
                .map(drop),
        ),
    ];
    for (kind, result) in attempts {
        assert!(
            matches!(
                result,
                Err(russh::Error::ChannelOpenFailure(
                    russh::ChannelOpenFailure::AdministrativelyProhibited
                ))
            ),
            "{kind}: {result:?}"
        );
    }
    // The connection itself is unharmed.
    let output = fixture
        .client
        .run("echo still here", RunOpts::default())
        .await
        .unwrap();
    assert_eq!(output.stdout_text(), "still here\n");
}
