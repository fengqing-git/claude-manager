//! `cm ssh-proxy`: what reaches standard output and standard error, and the exit status, for
//! every way a tunnel opens, carries bytes, and ends.

use std::io::Read;
use std::process::Output;

use serde_json::json;

use crate::endpoint::{ACCOUNT, Home, Incoming, Peer, TIMEOUT, run, text};

fn proxy(home: &Home) -> std::process::Command {
    home.cm(&["ssh-proxy", ACCOUNT])
}

/// Asserts a failure: nothing on standard output, exactly `line` on standard error.
fn assert_refused(output: &Output, line: &str) {
    assert_eq!(output.status.code(), Some(125), "{output:?}");
    assert_eq!(text(&output.stdout), "");
    assert_eq!(text(&output.stderr), format!("{line}\n"));
}

/// Every byte value, in an order that would show reordering, well past one frame of input.
fn payload() -> Vec<u8> {
    (0..300_000u32)
        .map(|index| (index.wrapping_mul(31) >> 3) as u8)
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn bytes_pass_unchanged_in_both_directions() {
    let home = Home::new();
    let listener = home.listen();
    let endpoint = tokio::spawn(async move {
        let mut peer = Peer::accept_tunnel(&listener).await;
        peer.open().await;
        let input = peer.receive_until_eof().await;
        // Reversed, so the output cannot be an echo made anywhere but here.
        let reply: Vec<u8> = input.iter().rev().copied().collect();
        for chunk in reply.chunks(70_000) {
            peer.data(chunk).await;
        }
        peer.exit().await;
        input
    });
    let sent = payload();
    let output = run(proxy(&home), sent.clone()).await;
    let received = endpoint.await.unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert!(received == sent, "the input changed on the way in");
    let expected: Vec<u8> = sent.iter().rev().copied().collect();
    assert!(
        output.stdout == expected,
        "the output changed on the way out"
    );
    assert_eq!(text(&output.stderr), "");
    assert!(!home.started_marker().exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn output_keeps_coming_after_the_end_of_input() {
    let home = Home::new();
    let listener = home.listen();
    let endpoint = tokio::spawn(async move {
        let mut peer = Peer::accept_tunnel(&listener).await;
        peer.open().await;
        peer.data(b"before ").await;
        let input = peer.receive_until_eof().await;
        peer.data(b"after ").await;
        peer.data(&input).await;
        peer.exit().await;
    });
    let output = run(proxy(&home), b"input".to_vec()).await;
    endpoint.await.unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "before after input");
    assert_eq!(text(&output.stderr), "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_far_side_closing_ends_the_program_while_input_stays_open() {
    let home = Home::new();
    let listener = home.listen();
    let endpoint = tokio::spawn(async move {
        let mut peer = Peer::accept_tunnel(&listener).await;
        peer.open().await;
        peer.data(b"goodbye").await;
        peer.exit().await;
    });
    let mut command = proxy(&home);
    let finished = tokio::task::spawn_blocking(move || {
        let mut child = command.spawn().unwrap();
        // Held open, as `ssh` holds it while it reads the last of the output.
        let stdin = child.stdin.take().unwrap();
        let mut stdout = Vec::new();
        child
            .stdout
            .take()
            .unwrap()
            .read_to_end(&mut stdout)
            .unwrap();
        let status = child.wait().unwrap();
        drop(stdin);
        (status, stdout)
    });
    let (status, stdout) = tokio::time::timeout(TIMEOUT, finished)
        .await
        .expect("cm ssh-proxy waited for the end of input")
        .unwrap();
    endpoint.await.unwrap();

    assert_eq!(status.code(), Some(0));
    assert_eq!(text(&stdout), "goodbye");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_tunnel_bytes_reach_standard_output() {
    let home = Home::new();
    let listener = home.listen();
    let endpoint = tokio::spawn(async move {
        let mut peer = Peer::accept_tunnel(&listener).await;
        peer.open().await;
        peer.control(&json!({"progress": {"phase": "waitingForLinux"}}))
            .await;
        peer.control(&json!({"ready": {}})).await;
        peer.data(b"SSH-2.0-OpenSSH\r\n").await;
        peer.control(&json!({"notice": {"code": "idle_stopped"}}))
            .await;
        peer.stderr(b"not for anyone").await;
        peer.exit().await;
    });
    let output = run(proxy(&home), Vec::new()).await;
    endpoint.await.unwrap();

    assert_eq!(output.status.code(), Some(0), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout), "SSH-2.0-OpenSSH\r\n");
    assert_eq!(text(&output.stderr), "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn without_a_background_service_it_says_so_and_starts_none() {
    let home = Home::new();
    let output = run(proxy(&home), Vec::new()).await;

    assert_refused(&output, "cm ssh-proxy: Claude Manager is not running");
    assert!(!home.started_marker().exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn each_refusal_is_exactly_one_line() {
    let cases = [
        (
            json!({"code": "ssh_access_disabled", "message": "SSH access is off for claude1"}),
            "cm ssh-proxy: SSH access is off for this account",
        ),
        (
            json!({"code": "instance_not_running", "message": "claude1 is not running"}),
            "cm ssh-proxy: the account is not running",
        ),
        (
            // What a background service from before SSH access answers.
            json!({
                "code": "invalid_request",
                "message": "unknown method \"ssh.connect\"",
                "params": {"method": "ssh.connect"},
            }),
            "cm ssh-proxy: the running Claude Manager does not support SSH access; restart Claude Manager",
        ),
        (
            json!({
                "code": "not_found",
                "message": "account x was not found",
                "params": {"what": "account", "reference": "x"},
            }),
            "cm ssh-proxy: no such account",
        ),
        (
            json!({"code": "guest_unreachable", "message": "first line\nsecond line"}),
            "cm ssh-proxy: connection failed (guest_unreachable)",
        ),
    ];
    for (error, line) in cases {
        let home = Home::new();
        let listener = home.listen();
        let endpoint = tokio::spawn(async move {
            let mut peer = Peer::accept_tunnel(&listener).await;
            peer.refuse(error).await;
        });
        let output = run(proxy(&home), b"SSH-2.0-OpenSSH\r\n".to_vec()).await;
        endpoint.await.unwrap();

        assert_refused(&output, line);
        assert!(!home.started_marker().exists(), "{line}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_background_service_of_another_version_is_one_line_too() {
    let home = Home::new();
    let listener = home.listen();
    let endpoint = tokio::spawn(async move {
        let (mut peer, _hello) = Peer::accept_hello(&listener).await;
        peer.control(&json!({"mismatch": {
            "protocol": 1,
            "daemonVersion": "0.0.1",
            "busy": false,
        }}))
        .await;
        // It must not be asked to stop: only a client that starts services replaces one.
        assert_eq!(peer.receive().await, None);
    });
    let output = run(proxy(&home), Vec::new()).await;
    endpoint.await.unwrap();

    assert_refused(
        &output,
        "cm ssh-proxy: the running Claude Manager is another version; restart Claude Manager",
    );
    assert!(!home.started_marker().exists());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tunnel_that_fails_midway_keeps_its_output_and_says_why_once() {
    let home = Home::new();
    let listener = home.listen();
    let endpoint = tokio::spawn(async move {
        let mut peer = Peer::accept_tunnel(&listener).await;
        peer.open().await;
        peer.data(b"partial").await;
        peer.control(&json!({"notice": {"code": "instance_stopping"}}))
            .await;
        peer.control(&json!({"error": {
            "code": "instance_not_running",
            "message": "claude1 stopped",
        }}))
        .await;
    });
    let output = run(proxy(&home), Vec::new()).await;
    endpoint.await.unwrap();

    assert_eq!(output.status.code(), Some(125));
    assert_eq!(text(&output.stdout), "partial");
    assert_eq!(
        text(&output.stderr),
        "cm ssh-proxy: the account is not running\n"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn losing_the_background_service_midway_is_one_line() {
    let home = Home::new();
    let listener = home.listen();
    let endpoint = tokio::spawn(async move {
        let mut peer = Peer::accept_tunnel(&listener).await;
        peer.open().await;
        peer.data(b"partial").await;
        drop(peer);
    });
    let output = run(proxy(&home), Vec::new()).await;
    endpoint.await.unwrap();

    assert_eq!(output.status.code(), Some(125));
    assert_eq!(text(&output.stdout), "partial");
    assert_eq!(
        text(&output.stderr),
        "cm ssh-proxy: lost the connection to Claude Manager\n"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_reader_that_went_away_ends_the_program() {
    let home = Home::new();
    let listener = home.listen();
    let endpoint = tokio::spawn(async move {
        let mut peer = Peer::accept_tunnel(&listener).await;
        peer.open().await;
        // Until the program notices nobody reads and hangs up.
        peer.flood().await;
    });
    let mut command = proxy(&home);
    let finished = tokio::task::spawn_blocking(move || {
        let mut child = command.spawn().unwrap();
        let stdin = child.stdin.take().unwrap();
        drop(child.stdout.take());
        let mut stderr = String::new();
        child
            .stderr
            .take()
            .unwrap()
            .read_to_string(&mut stderr)
            .unwrap();
        let status = child.wait().unwrap();
        drop(stdin);
        (status, stderr)
    });
    let (status, stderr) = tokio::time::timeout(TIMEOUT, finished)
        .await
        .expect("cm ssh-proxy kept running without a reader")
        .unwrap();
    endpoint.await.unwrap();

    assert_eq!(status.code(), Some(128 + 13));
    assert_eq!(stderr, "");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hangup_from_ssh_ends_the_program() {
    let home = Home::new();
    let listener = home.listen();
    let (opened, is_open) = tokio::sync::oneshot::channel();
    let endpoint = tokio::spawn(async move {
        let mut peer = Peer::accept_tunnel(&listener).await;
        peer.open().await;
        peer.data(b"ready").await;
        opened.send(()).unwrap();
        // The connection closes when the program is gone; nothing is sent first.
        while let Some(incoming) = peer.receive().await {
            assert!(matches!(incoming, Incoming::Data(_)), "{incoming:?}");
        }
    });
    let mut command = proxy(&home);
    let mut child = tokio::task::spawn_blocking(move || command.spawn().unwrap())
        .await
        .unwrap();
    tokio::time::timeout(TIMEOUT, is_open)
        .await
        .expect("the tunnel did not open")
        .unwrap();
    // `ssh` ends its ProxyCommand this way, with its end of the pipes still open.
    let pid = nix::unistd::Pid::from_raw(i32::try_from(child.id()).unwrap());
    nix::sys::signal::kill(pid, nix::sys::signal::Signal::SIGHUP).unwrap();
    let finished = tokio::task::spawn_blocking(move || child.wait().unwrap());
    let status = tokio::time::timeout(TIMEOUT, finished)
        .await
        .expect("cm ssh-proxy outlived the hangup")
        .unwrap();
    tokio::time::timeout(TIMEOUT, endpoint)
        .await
        .expect("the connection stayed open")
        .unwrap();

    assert_eq!(
        std::os::unix::process::ExitStatusExt::signal(&status),
        Some(1)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_by_hand_in_a_terminal_it_explains_itself_in_one_line() {
    let home = Home::new();
    let output = tokio::task::spawn_blocking(move || in_a_terminal(&home))
        .await
        .unwrap();
    let (status, screen) = output;
    assert_eq!(status, 2, "{screen}");
    let lines: Vec<&str> = screen.lines().collect();
    assert_eq!(lines.len(), 1, "{screen}");
    assert!(lines[0].contains("cm ssh enable"), "{screen}");
}

/// Runs `cm ssh-proxy` with a terminal as its input and output; returns its exit status and
/// what the terminal showed.
fn in_a_terminal(home: &Home) -> (u32, String) {
    use portable_pty::{CommandBuilder, PtySize, native_pty_system};

    let pair = native_pty_system()
        .openpty(PtySize {
            rows: 24,
            cols: 200,
            pixel_width: 0,
            pixel_height: 0,
        })
        .unwrap();
    let mut builder = CommandBuilder::new(env!("CARGO_BIN_EXE_cm"));
    builder.args(["ssh-proxy", ACCOUNT]);
    builder.cwd(home.dir.path());
    builder.env("CM_HOME", home.data());
    builder.env("CM_USER_HOME", home.dir.path());
    builder.env("CM_PROFILE", "dev");
    builder.env("CM_DAEMON_BIN", home.daemon_program());
    builder.env("LANG", "en_US.UTF-8");
    builder.env("NO_COLOR", "1");
    let mut child = pair.slave.spawn_command(builder).unwrap();
    drop(pair.slave);
    let mut reader = pair.master.try_clone_reader().unwrap();
    let screen = std::thread::spawn(move || {
        let mut screen = Vec::new();
        let mut buffer = [0; 4096];
        while let Ok(len @ 1..) = reader.read(&mut buffer) {
            screen.extend_from_slice(&buffer[..len]);
        }
        screen
    });
    let status = child.wait().unwrap().exit_code();
    drop(pair.master);
    let screen = screen.join().unwrap();
    assert!(!home.started_marker().exists());
    (status, String::from_utf8_lossy(&screen).into_owned())
}
