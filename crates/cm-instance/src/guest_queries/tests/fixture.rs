//! A home folder with `/proc` and `/run/utmp` as Linux would show them, the one-shot scripts
//! run there, and the helper as a local process behind the same `Connection` as over SSH.

use std::fs;
use std::io::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use cm_guest::{ExitStatus, Output, SessionEvent};
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use super::super::HELPER;
use super::super::connection::{Connection, Life};
use super::super::frame::{self, Query};

pub(super) const SESSION: &str = "6f1d2c3b-4a5e-4f60-8172-93a4b5c6d7e8";
pub(super) const OTHER: &str = "7a2e3d4c-5b6f-4071-9283-a4b5c6d7e8f9";
const BOOT: i32 = 1_800_000_000;

pub(super) fn has_python() -> bool {
    let output = cm_platform::std_child_output(Command::new("python3").args([
        "-I",
        "-c",
        "import sys; print(sys.version_info >= (3, 9))",
    ]));
    let usable = output.is_ok_and(|output| output.stdout.starts_with(b"True"));
    if !usable {
        eprintln!("skipped: no python3 3.9 or later");
    }
    usable
}

pub(super) fn later() -> Instant {
    Instant::now() + Duration::from_secs(30)
}

/// A home folder, and `/proc` and `/run/utmp` as Linux would show them.
pub(super) struct Linux {
    _folder: tempfile::TempDir,
    pub(super) home: PathBuf,
    proc: PathBuf,
    utmp: PathBuf,
}

impl Linux {
    pub(super) fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().to_path_buf();
        let linux = Self {
            _folder: folder,
            home: root.join("home"),
            proc: root.join("proc"),
            utmp: root.join("utmp"),
        };
        fs::create_dir_all(&linux.home).unwrap();
        let mut record = vec![0_u8; 384];
        record[..2].copy_from_slice(&2_i16.to_ne_bytes());
        record[340..344].copy_from_slice(&BOOT.to_ne_bytes());
        fs::write(&linux.utmp, record).unwrap();
        linux
    }

    /// `conversation.py` looking at this `/proc` and `/run/utmp`.
    pub(super) fn conversation_script(&self) -> String {
        let script = crate::conversation_files::SCRIPT
            .replace("PROC = \"/proc\"", &format!("PROC = {:?}", self.proc))
            .replace("UTMP = \"/run/utmp\"", &format!("UTMP = {:?}", self.utmp));
        assert!(!script.contains("\"/proc\"") && !script.contains("\"/run/utmp\""));
        script
    }

    /// A process started `started_s` into the boot, and its registration written at
    /// `registered_s`.
    pub(super) fn process(
        &self,
        pid: u32,
        command: &str,
        started_s: u64,
        session: &str,
        registered_s: u64,
    ) {
        let folder = self.proc.join(pid.to_string());
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("cmdline"), command.replace(' ', "\0")).unwrap();
        let before = vec!["0"; 18].join(" ");
        let ticks = started_s * 100;
        fs::write(
            folder.join("stat"),
            format!("{pid} (node) S {before} {ticks} 0 0\n"),
        )
        .unwrap();
        let boot_ms = u64::try_from(BOOT).unwrap() * 1000;
        let registration = json!({
            "pid": pid,
            "sessionId": session,
            "status": "busy",
            "startedAt": boot_ms + registered_s * 1000,
        });
        let sessions = self.home.join(".claude/sessions");
        fs::create_dir_all(&sessions).unwrap();
        fs::write(
            sessions.join(format!("{pid}.json")),
            registration.to_string(),
        )
        .unwrap();
    }

    pub(super) fn transcript(&self, project: &str, session: &str, text: &str, mtime_s: u64) -> u64 {
        let path = self
            .home
            .join(format!(".claude/projects/{project}/{session}.jsonl"));
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let records = [
            json!({"type": "user", "cwd": "/home/zoe/app", "timestamp": "2026-11-17T08:00:00.000Z",
                "message": {"role": "user", "content": text}, "entrypoint": "cli"}),
            json!({"type": "ai-title", "aiTitle": format!("About {text}")}),
        ];
        let body: String = records.iter().map(|record| format!("{record}\n")).collect();
        fs::write(&path, &body).unwrap();
        let time = std::time::UNIX_EPOCH + Duration::from_secs(mtime_s);
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(time)
            .unwrap();
        u64::try_from(body.len()).unwrap()
    }

    /// The one-shot command: the script with `arguments` and `input` on its stdin.
    pub(super) fn one_shot(&self, script: &str, arguments: &[&str], input: &[u8]) -> Output {
        let mut command = Command::new("python3");
        command
            .arg("-I")
            .arg("-c")
            .arg(script)
            .args(arguments)
            .current_dir(&self.home)
            .env("HOME", &self.home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        let mut child = cm_platform::spawn_std_child(&mut command).unwrap();
        child.stdin.take().unwrap().write_all(input).unwrap();
        let output = child.wait_with_output().unwrap();
        let code = output.status.code().unwrap();
        Output {
            status: ExitStatus::Code(u32::try_from(code).unwrap()),
            stdout: output.stdout,
            stderr: output.stderr,
            truncated: false,
        }
    }

    pub(super) fn helper_command(&self) -> tokio::process::Command {
        let mut command = tokio::process::Command::new("python3");
        command
            .arg("-I")
            .arg("-c")
            .arg(HELPER)
            .current_dir(&self.home)
            .env("HOME", &self.home)
            .env_remove("CLAUDE_CONFIG_DIR")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true);
        command
    }

    /// The helper as a local process, behind the same [`Connection`] as over SSH.
    pub(super) fn helper(&self, conversation: &str, list: &str) -> Local {
        let mut child = cm_platform::spawn_child(&mut self.helper_command()).unwrap();
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let (events, received) = mpsc::channel(64);
        tokio::spawn(async move {
            let mut buffer = vec![0; 64 * 1024];
            while let Ok(read) = stdout.read(&mut buffer).await
                && read > 0
            {
                let data = Bytes::copy_from_slice(&buffer[..read]);
                if events.send(SessionEvent::Stdout(data)).await.is_err() {
                    return;
                }
            }
            let _ = events.send(SessionEvent::Eof).await;
        });
        let life = Life::new(CancellationToken::new(), Arc::default());
        let (connection, mut frames) = Connection::new(received, life);
        tokio::spawn(async move {
            while let Some(frame) = frames.recv().await {
                if stdin.write_all(&frame).await.is_err() {
                    break;
                }
            }
        });
        connection.send_sources(frame::sources(conversation, list));
        Local {
            connection,
            _child: child,
        }
    }
}

pub(super) struct Local {
    pub(super) connection: Connection,
    _child: tokio::process::Child,
}

impl Local {
    pub(super) async fn ask(&self, query: Query, input: &[u8], limit: usize) -> Output {
        self.connection
            .ask(query, input, limit, later())
            .await
            .unwrap()
    }
}

/// Registered: one live conversation, one whose number another program took, one gone.
pub(super) fn with_registrations(linux: &Linux) {
    linux.process(
        4100,
        "/home/u/.local/bin/claude --resume x",
        90,
        SESSION,
        100,
    );
    linux.process(4300, "/usr/sbin/sshd -D", 95, OTHER, 100);
    let sessions = linux.home.join(".claude/sessions");
    fs::write(
        sessions.join("4400.json"),
        format!(r#"{{"pid":4400,"sessionId":"{OTHER}"}}"#),
    )
    .unwrap();
}
