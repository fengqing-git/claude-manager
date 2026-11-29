//! A scripted endpoint that stands in for the background service, speaking the wire format
//! by hand, and the `cm` program pointed at it.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::time::Duration;

use cm_model::Profile;
use cm_platform::Paths;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

pub const ACCOUNT: &str = "01920000-0000-7000-8000-000000000001";
pub const TIMEOUT: Duration = Duration::from_secs(30);
const CONTROL: u8 = 1;
const DATA: u8 = 2;
const STDERR: u8 = 3;

/// A folder laid out like Claude Manager's data, with or without something listening.
pub struct Home {
    pub dir: TempDir,
}

impl Home {
    pub fn new() -> Self {
        Self {
            dir: TempDir::new().unwrap(),
        }
    }

    pub fn data(&self) -> PathBuf {
        self.dir.path().join("data")
    }

    pub fn listen(&self) -> UnixListener {
        let paths = Paths::with_root(Profile::Dev, self.data());
        std::fs::create_dir_all(paths.run_dir()).unwrap();
        UnixListener::bind(paths.socket()).unwrap()
    }

    /// A program that leaves a file behind if anything ever starts it.
    pub fn daemon_program(&self) -> PathBuf {
        let program = self.dir.path().join("cm-daemon");
        let script = format!("#!/bin/sh\ntouch '{}'\n", self.started_marker().display());
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        program
    }

    pub fn started_marker(&self) -> PathBuf {
        self.dir.path().join("daemon-was-started")
    }

    /// `cm` with `args`, pointed at this folder and unable to start a background service
    /// without leaving a trace.
    pub fn cm(&self, args: &[&str]) -> std::process::Command {
        let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_cm"));
        command
            .current_dir(self.dir.path())
            .env("CM_HOME", self.data())
            .env("CM_USER_HOME", self.dir.path())
            .env("CM_PROFILE", "dev")
            .env("CM_DAEMON_BIN", self.daemon_program())
            .env("NO_COLOR", "1")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        command
    }
}

/// The endpoint's side of one connection.
pub struct Peer {
    stream: UnixStream,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Incoming {
    Data(Vec<u8>),
    Command(Value),
}

impl Peer {
    /// Accepts a connection and reads its hello, answering nothing yet.
    pub async fn accept_hello(listener: &UnixListener) -> (Self, Value) {
        let (stream, _) = listener.accept().await.unwrap();
        let mut peer = Self { stream };
        let Some(Incoming::Command(hello)) = peer.receive().await else {
            panic!("expected a hello");
        };
        (peer, hello)
    }

    /// Accepts a connection, shakes hands as a service whose user picked Chinese, and
    /// returns the first request.
    pub async fn accept(listener: &UnixListener) -> (Self, Value) {
        Self::accept_speaking(listener, "zh-TW").await
    }

    async fn accept_speaking(listener: &UnixListener, language: &str) -> (Self, Value) {
        let (mut peer, hello) = Self::accept_hello(listener).await;
        assert_eq!(hello["hello"]["client"], "cli");
        peer.control(&json!({"welcome": {
            "protocol": hello["hello"]["protocol"],
            "daemonVersion": "0.0.0",
            "pid": 1,
            "profile": "dev",
            "language": language,
        }}))
        .await;
        let Some(Incoming::Command(request)) = peer.receive().await else {
            panic!("expected a request");
        };
        (peer, request)
    }

    /// Answers every request on one connection with what `answer` gives for its method and
    /// parameters, until the connection closes. Returns the calls in the order they came.
    pub async fn serve_requests(
        listener: &UnixListener,
        language: &str,
        answer: impl Fn(&str, &Value) -> Result<Value, Value>,
    ) -> Vec<(String, Value)> {
        let (mut peer, first) = Self::accept_speaking(listener, language).await;
        let mut calls = Vec::new();
        let mut next = Some(first);
        loop {
            let request = match next.take() {
                Some(request) => request,
                None => match peer.receive().await {
                    Some(Incoming::Command(request)) => request,
                    Some(Incoming::Data(_)) => panic!("raw data on a request connection"),
                    None => return calls,
                },
            };
            let method = request["method"].as_str().unwrap().to_owned();
            let reply = match answer(&method, &request["params"]) {
                Ok(result) => json!({"id": request["id"], "result": result}),
                Err(error) => json!({"id": request["id"], "error": error}),
            };
            calls.push((method, request["params"].clone()));
            peer.control(&reply).await;
        }
    }

    /// Accepts a connection and checks that it asks for a tunnel to the account.
    pub async fn accept_tunnel(listener: &UnixListener) -> Self {
        let (peer, request) = Self::accept(listener).await;
        assert_eq!(request["method"], "ssh.connect");
        assert_eq!(request["params"], json!({"instance": ACCOUNT}));
        peer
    }

    pub async fn open(&mut self) {
        self.control(&json!({"id": 1, "result": {}})).await;
    }

    pub async fn refuse(&mut self, error: Value) {
        self.control(&json!({"id": 1, "error": error})).await;
    }

    pub async fn receive(&mut self) -> Option<Incoming> {
        let len = self.stream.read_u32().await.ok()? as usize;
        let mut body = vec![0; len];
        self.stream.read_exact(&mut body).await.ok()?;
        let payload = body.split_off(1);
        match body[0] {
            CONTROL => Some(Incoming::Command(serde_json::from_slice(&payload).unwrap())),
            DATA => Some(Incoming::Data(payload)),
            tag => panic!("unexpected frame tag {tag}"),
        }
    }

    /// Everything sent as input until the end of input is announced.
    pub async fn receive_until_eof(&mut self) -> Vec<u8> {
        let mut input = Vec::new();
        loop {
            match self.receive().await {
                Some(Incoming::Data(bytes)) => input.extend_from_slice(&bytes),
                Some(Incoming::Command(command)) => {
                    assert_eq!(command, json!({"eof": {}}));
                    return input;
                }
                None => panic!("the connection closed before the end of input"),
            }
        }
    }

    pub async fn control(&mut self, message: &Value) {
        self.frame(CONTROL, &serde_json::to_vec(message).unwrap())
            .await;
    }

    pub async fn data(&mut self, bytes: &[u8]) {
        self.frame(DATA, bytes).await;
    }

    /// A frame of a session's standard error, which a tunnel has none of.
    pub async fn stderr(&mut self, bytes: &[u8]) {
        self.frame(STDERR, bytes).await;
    }

    /// Sends data until the other end stops taking it.
    pub async fn flood(&mut self) {
        let mut frame = Vec::new();
        encode(&mut frame, DATA, &[b'x'; 64 * 1024]);
        while self.stream.write_all(&frame).await.is_ok() {}
    }

    async fn frame(&mut self, tag: u8, payload: &[u8]) {
        let mut frame = Vec::new();
        encode(&mut frame, tag, payload);
        self.stream.write_all(&frame).await.unwrap();
        self.stream.flush().await.unwrap();
    }

    pub async fn exit(mut self) {
        self.control(&json!({"exit": {"code": 0}})).await;
    }
}

/// Runs `cm` to its end with `input` on standard input, closed after it.
pub async fn run(command: std::process::Command, input: Vec<u8>) -> Output {
    let finished = tokio::task::spawn_blocking(move || {
        let mut command = command;
        let mut child = command.spawn().unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let writer = std::thread::spawn(move || {
            let _ = stdin.write_all(&input);
        });
        let output = child.wait_with_output().unwrap();
        writer.join().unwrap();
        output
    });
    tokio::time::timeout(TIMEOUT, finished)
        .await
        .expect("cm did not end")
        .unwrap()
}

pub fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

/// `u32 big-endian length | u8 tag | payload`, where the length covers the tag.
fn encode(frame: &mut Vec<u8>, tag: u8, payload: &[u8]) {
    let len = u32::try_from(payload.len() + 1).unwrap();
    frame.extend_from_slice(&len.to_be_bytes());
    frame.push(tag);
    frame.extend_from_slice(payload);
}
