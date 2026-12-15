//! A daemon for the host's tests: starts `cm-plugin-host run`, speaks the channel with it, and
//! answers its calls.

#![allow(dead_code, clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::OnceLock;
use std::time::Duration;

use cm_plugin_channel::{
    ApiError, Call, CallResult, ExportError, FrameCodec, FromDaemon, FromPlugin, Invoke, LogLine,
    PROTOCOL, Subscribe, Welcome,
};
use futures::{SinkExt, StreamExt};
use serde_json::Value;
use tokio::io::AsyncReadExt;
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::task::JoinHandle;
use tokio_util::codec::{FramedRead, FramedWrite};

/// The host under test: this build's, or the one `CM_PLUGIN_HOST_BIN` names, such as a signed
/// release build.
pub fn host_program() -> PathBuf {
    std::env::var_os("CM_PLUGIN_HOST_BIN").map_or_else(
        || PathBuf::from(env!("CARGO_BIN_EXE_cm-plugin-host")),
        PathBuf::from,
    )
}

/// How long the tests wait for any one message.
const PATIENCE: Duration = Duration::from_secs(20);

/// The test plugin's component, built by `just test-plugin-host`.
pub fn plugin() -> PathBuf {
    std::env::var_os("CM_PLUGIN_HOST_TEST_PLUGIN")
        .map(PathBuf::from)
        .expect("CM_PLUGIN_HOST_TEST_PLUGIN names the test plugin: just test-plugin-host")
}

pub fn scratch() -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("cm-plugin-host");
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// `cm-plugin-host precompile`, with its exit status, summary and diagnostics.
pub fn precompile(component: &Path, out: &Path) -> (ExitStatus, Value, String) {
    let output = std::process::Command::new(host_program())
        .arg("precompile")
        .arg(component)
        .arg(out)
        .output()
        .unwrap();
    let summary = serde_json::from_slice(&output.stdout).unwrap_or(Value::Null);
    (
        output.status,
        summary,
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

/// The test plugin, compiled once for all tests of this run.
pub fn compiled() -> &'static Path {
    static COMPILED: OnceLock<PathBuf> = OnceLock::new();
    COMPILED.get_or_init(|| {
        let out = scratch().join("test-plugin.cwasm");
        let (status, _, diagnostics) = precompile(&plugin(), &out);
        assert!(status.success(), "{diagnostics}");
        out
    })
}

pub struct Host {
    child: Child,
    frames: FramedRead<ChildStdout, FrameCodec>,
    sink: Option<FramedWrite<ChildStdin, FrameCodec>>,
    stderr: JoinHandle<String>,
    next_id: u64,
    /// Every log line so far.
    pub logs: Vec<LogLine>,
    /// Calls not answered yet, when `hold` is set.
    pub held: Vec<Call>,
    pub hold: bool,
    pub subscriptions: Vec<Subscribe>,
    /// Calls seen in all.
    pub calls: usize,
    /// The most calls that were open at once.
    pub most_open: usize,
}

impl Host {
    pub async fn start(component: &Path, extra: &[&str]) -> Self {
        let mut child = Command::new(host_program())
            .args([
                "run",
                "--plugin",
                "test.plugin",
                "--version",
                "1.0.0",
                "--component",
            ])
            .arg(component)
            .args(extra)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stderr = child.stderr.take().unwrap();
        let stderr = tokio::spawn(async move {
            let mut text = String::new();
            let _ = stderr.read_to_string(&mut text).await;
            text
        });
        let mut host = Self {
            frames: FramedRead::new(child.stdout.take().unwrap(), FrameCodec::new()),
            sink: Some(FramedWrite::new(
                child.stdin.take().unwrap(),
                FrameCodec::new(),
            )),
            child,
            stderr,
            next_id: 1,
            logs: Vec::new(),
            held: Vec::new(),
            hold: false,
            subscriptions: Vec::new(),
            calls: 0,
            most_open: 0,
        };
        let Some(FromPlugin::Hello(hello)) = host.next().await else {
            panic!("no hello");
        };
        assert_eq!(hello.plugin, "test.plugin");
        host.send(FromDaemon::Welcome(Welcome {
            protocol: PROTOCOL,
            extensions: Vec::new(),
        }))
        .await;
        host
    }

    /// The next message; `None` once the host has closed its output.
    pub async fn next(&mut self) -> Option<FromPlugin> {
        let frame = tokio::time::timeout(PATIENCE, self.frames.next())
            .await
            .expect("a message in time")?;
        Some(FromPlugin::from_frame(&frame.unwrap()).unwrap())
    }

    pub async fn send(&mut self, message: FromDaemon) {
        let sink = self.sink.as_mut().expect("standard input is open");
        sink.send(message.to_frame().unwrap()).await.unwrap();
    }

    pub async fn invoke(&mut self, export: &str, args: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(FromDaemon::Invoke(Invoke {
            id,
            export: export.into(),
            args,
        }))
        .await;
        id
    }

    pub async fn answer(&mut self, call: &Call, outcome: Result<Value, ApiError>) {
        self.send(FromDaemon::Result(CallResult::new(call.id, outcome)))
            .await;
    }

    /// Reads until `done` takes a message, answering calls with `null` unless `hold` is set
    /// and every subscription with success. `None` when the host ends first.
    pub async fn until<T>(&mut self, mut done: impl FnMut(&FromPlugin) -> Option<T>) -> Option<T> {
        loop {
            let message = self.next().await?;
            if let Some(found) = done(&message) {
                self.record(message).await;
                return Some(found);
            }
            self.record(message).await;
        }
    }

    async fn record(&mut self, message: FromPlugin) {
        match message {
            FromPlugin::Log(line) => self.logs.push(line),
            FromPlugin::Call(call) => {
                self.calls += 1;
                if self.hold {
                    self.held.push(call);
                    self.most_open = self.most_open.max(self.held.len());
                } else {
                    self.most_open = self.most_open.max(1);
                    self.answer(&call, Ok(Value::Null)).await;
                }
            }
            FromPlugin::Subscribe(subscribe) => {
                self.send(FromDaemon::Result(CallResult::new(
                    subscribe.id,
                    Ok(Value::Null),
                )))
                .await;
                self.subscriptions.push(subscribe);
            }
            _ => {}
        }
    }

    pub async fn reply(&mut self, id: u64) -> Result<Value, ExportError> {
        self.until(|message| match message {
            FromPlugin::Reply(reply) if reply.id == id => Some(reply.outcome.clone()),
            _ => None,
        })
        .await
        .expect("a reply before the host ended")
    }

    /// Waits for a log line that contains `text`.
    pub async fn log_containing(&mut self, text: &str) -> LogLine {
        if let Some(line) = self.logs.iter().find(|line| line.message.contains(text)) {
            return line.clone();
        }
        self.until(|message| match message {
            FromPlugin::Log(line) if line.message.contains(text) => Some(line.clone()),
            _ => None,
        })
        .await
        .unwrap_or_else(|| panic!("no log line with {text:?} in {:?}", self.logs))
    }

    /// Reads to the end of the host's output and waits for it to exit.
    pub async fn ended(mut self) -> (ExitStatus, Vec<LogLine>, String) {
        while self.next().await.is_some() {}
        let status = tokio::time::timeout(PATIENCE, self.child.wait())
            .await
            .expect("the host exits")
            .unwrap();
        let stderr = self.stderr.await.unwrap_or_default();
        (status, self.logs, stderr)
    }

    /// Closes standard input, as the daemon does to stop a plugin.
    pub async fn close(mut self) -> (ExitStatus, Vec<LogLine>, String) {
        self.sink = None;
        self.ended().await
    }

    pub fn pid(&self) -> Option<u32> {
        self.child.id()
    }
}
