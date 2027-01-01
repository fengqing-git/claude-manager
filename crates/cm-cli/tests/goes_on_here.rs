//! `cm shell` with an agy that goes on with a conversation the app is at work on: it asks before that
//! ends, whenever the daemon says so. The daemon is a scripted one.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

mod common;

use cm_model::Profile;
use cm_platform::Paths;
use cm_proto::{ExitStatus, PROTOCOL_VERSION, StreamEvent};
use common::pty::Terminal;
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::mpsc;

const CONTROL: u8 = 1;
const TERMINAL: &str = "7a1d3c5e-2b4f-4a6c-9d8e-0f1a2b3c4d5e";

/// When the daemon says that the app is at work: before it takes the terminal, or once it did.
#[derive(Clone, Copy)]
enum Says {
    AtOnce,
    Later,
}

struct Wire(UnixStream);

impl Wire {
    async fn next(&mut self) -> Option<Value> {
        let length = self.0.read_u32().await.ok()?;
        let mut frame = vec![0; length.try_into().unwrap()];
        self.0.read_exact(&mut frame).await.ok()?;
        assert_eq!(frame[0], CONTROL);
        Some(serde_json::from_slice(&frame[1..]).unwrap())
    }

    async fn send(&mut self, message: Value) {
        let mut frame = vec![CONTROL];
        serde_json::to_writer(&mut frame, &message).unwrap();
        let length = frame.len().try_into().unwrap();
        self.0.write_u32(length).await.unwrap();
        self.0.write_all(&frame).await.unwrap();
    }
}

/// Opens the terminal only for whoever agreed. What each one said of that comes out of the channel.
fn daemon(listener: UnixListener, says: Says) -> mpsc::UnboundedReceiver<bool> {
    let (asked, all) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(answer(Wire(stream), says, asked.clone()));
        }
    });
    all
}

async fn answer(mut wire: Wire, says: Says, asked: mpsc::UnboundedSender<bool>) {
    wire.next().await.unwrap();
    wire.send(json!({ "welcome": {
        "protocol": PROTOCOL_VERSION, "daemonVersion": env!("CARGO_PKG_VERSION"), "pid": 1,
        "profile": "dev", "language": "en",
    } }))
    .await;
    while let Some(request) = wire.next().await {
        let id = &request["id"];
        assert_eq!(request["method"], "terminal.attach", "{request}");
        let has_agreed = request["params"]["stopsWork"] == json!(true);
        asked.send(has_agreed).unwrap();
        let busy = json!({
            "code": "conversation_in_use", "message": "at work",
            "params": { "place": "linux", "atWork": "true" },
        });
        let taken = json!({ "id": id, "result": { "sessionId": TERMINAL } });
        match says {
            _ if has_agreed => {
                wire.send(taken).await;
                wire.send(json!(StreamEvent::Ready {})).await;
                let status = ExitStatus::Code(0);
                wire.send(json!(StreamEvent::Exit(status))).await;
            }
            Says::AtOnce => wire.send(json!({ "id": id, "error": busy })).await,
            Says::Later => {
                wire.send(taken).await;
                wire.send(json!({ "error": busy })).await;
            }
        }
    }
}

/// What `cm` ended with, what it showed, and what each of its terminals said of the app's work.
async fn goes_on(says: Says, reply: &[u8]) -> (u32, String, Vec<bool>) {
    let folder = TempDir::new().unwrap();
    let paths = Paths::with_root(Profile::Dev, folder.path().join("data"));
    std::fs::create_dir_all(paths.socket().parent().unwrap()).unwrap();
    let mut asked = daemon(UnixListener::bind(paths.socket()).unwrap(), says);
    let (data, home) = (paths.data_dir().to_str().unwrap(), folder.path());
    let env = [
        ("CM_HOME", data),
        ("CM_USER_HOME", home.to_str().unwrap()),
        ("CM_PROFILE", "dev"),
        ("CM_DAEMON_BIN", "/nonexistent/cm-daemon"),
        ("NO_COLOR", "1"),
    ];
    let session = "0f4e2c1a-7b3d-4e5f-8a9b-1c2d3e4f5a6b";
    let args = ["shell", "Work", "--", "agy", "--conversation", session];
    let mut terminal = Terminal::run_in(home, &args, env);
    terminal.wait_for("[y/N]").await;
    terminal.send(reply);
    let shown = terminal.text();
    let code = terminal.exit_code().await;
    let mut all = Vec::new();
    while let Ok(one) = asked.try_recv() {
        all.push(one);
    }
    (code, shown, all)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn it_asks_once_whenever_the_app_turns_out_to_be_at_work() {
    for says in [Says::AtOnce, Says::Later] {
        let (code, shown, asked) = goes_on(says, b"y\r").await;
        assert_eq!((code, asked), (0, vec![false, true]), "{shown}");
        assert!(shown.contains("Antigravity"), "{shown}");
        let (code, shown, asked) = goes_on(says, b"n\r").await;
        assert_eq!((code, asked), (125, vec![false]), "{shown}");
    }
}
