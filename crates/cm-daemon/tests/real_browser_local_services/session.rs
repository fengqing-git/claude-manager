use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use cm_client::{ConnectOptions, Session, SessionControl, SessionEvent};
use cm_proto::{AttachParams, ClientKind, ExitStatus, Program, TerminalEnv};
use serde_json::{Value, json};
use tokio::io::AsyncReadExt;

use super::config::{Result, Seed, ensure, save};
use super::daemon::{Account, Owned};

pub struct Guest {
    pub nonce: String,
    pub ready: Value,
    session: Session,
    control: SessionControl,
    pending: Vec<u8>,
    ended: Option<ExitStatus>,
    eof: bool,
}

impl Guest {
    pub async fn start(owned: &Owned, account: &Account, port: u16) -> Result<Self> {
        let mut source = include_str!("controller.py").to_owned();
        for (key, value) in [
            ("__CM_FIXTURE_SERVER__", include_str!("server.py")),
            ("__CM_FIXTURE_PINS__", include_str!("dependency-pins.json")),
            ("__CM_FIXTURE_HMR_HELPER__", include_str!("hmr.py")),
            ("__CM_FIXTURE_HMR_SERVER__", include_str!("hmr_server.mjs")),
        ] {
            source = source.replace(
                key,
                &serde_json::to_string(value).map_err(|error| error.to_string())?,
            );
        }
        let session = cm_client::attach(
            &ConnectOptions::existing(ClientKind::Cli, owned.paths.socket()),
            AttachParams {
                instance: account.id.to_string(),
                program: Program::Shell {
                    argv: Some(vec![
                        "/usr/bin/python3".into(),
                        "-I".into(),
                        "-u".into(),
                        "-c".into(),
                        source,
                    ]),
                },
                cwd: account.project.to_string_lossy().into_owned(),
                tty: None,
                env: TerminalEnv::default(),
                origin: "owned local-browser acceptance".into(),
                clipboard: false,
                sub_session: false,
            },
        )
        .await
        .map_err(|error| error.code.to_string())?;
        let control = session.control();
        let mut guest = Self {
            nonce: account.nonce.clone(),
            ready: Value::Null,
            session,
            control,
            pending: Vec::new(),
            ended: None,
            eof: false,
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
        loop {
            let event = guest.event(deadline).await?;
            ensure(event.is_some(), "guest shell ended before Ready")?;
            if matches!(event, Some(SessionEvent::Ready)) {
                break;
            }
        }
        guest
            .send(json!({"nonce":account.nonce,"port":port}))
            .await?;
        let ready = guest.line("ready", Duration::from_secs(20)).await?;
        ensure(
            ready["nonce"] == account.nonce
                && ready["server"]["bind"] == "127.0.0.1"
                && ready["server"]["port"] == port
                && ready["boot_id"].as_str().is_some_and(|id| id.len() == 36),
            "guest server identity differs",
        )?;
        guest.ready = ready;
        Ok(guest)
    }

    async fn event(&mut self, deadline: tokio::time::Instant) -> Result<Option<SessionEvent>> {
        let event = tokio::time::timeout_at(deadline, self.session.next_event())
            .await
            .map_err(|_| "guest session deadline exceeded")?;
        match &event {
            Some(SessionEvent::Stdout(bytes)) => {
                ensure(
                    self.pending.len().saturating_add(bytes.len()) <= 4 * 1024 * 1024,
                    "guest output exceeded its bound",
                )?;
                self.pending.extend_from_slice(bytes);
            }
            Some(SessionEvent::Stderr(_)) => {
                return Err("unexpected guest controller stderr".into());
            }
            Some(SessionEvent::Exit(status)) => self.ended = Some(*status),
            Some(SessionEvent::Failed(error)) => return Err(error.code.to_string()),
            Some(SessionEvent::Clipboard(_)) => {
                return Err("fixture unexpectedly accessed clipboard".into());
            }
            None => self.eof = true,
            _ => {}
        }
        Ok(event)
    }

    pub async fn send(&self, value: Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(&value).map_err(|error| error.to_string())?;
        ensure(
            bytes.len() <= 2 * 1024 * 1024,
            "fixture command exceeded its bound",
        )?;
        bytes.push(b'\n');
        self.control
            .send_input(Bytes::from(bytes))
            .await
            .map_err(|error| error.code.to_string())
    }

    pub async fn line(&mut self, stage: &str, duration: Duration) -> Result<Value> {
        let deadline = tokio::time::Instant::now() + duration;
        loop {
            if let Some(end) = self.pending.iter().position(|byte| *byte == b'\n') {
                let line = self.pending.drain(..=end).collect::<Vec<_>>();
                let value: Value = serde_json::from_slice(&line)
                    .map_err(|error| format!("guest controller JSON: {error}"))?;
                if value["stage"] == "error" {
                    let kind = value["kind"]
                        .as_str()
                        .filter(|kind| {
                            !kind.is_empty()
                                && kind.len() <= 64
                                && kind
                                    .bytes()
                                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
                        })
                        .unwrap_or("unknown");
                    return Err(format!("guest_controller.{kind}"));
                }
                ensure(value["stage"] == stage, "unexpected guest controller stage")?;
                return Ok(value);
            }
            ensure(
                self.event(deadline).await?.is_some(),
                "guest controller ended before its reply",
            )?;
        }
    }

    pub async fn command(&mut self, value: Value, stage: &str) -> Result<Value> {
        self.send(value).await?;
        self.line(stage, Duration::from_secs(200)).await
    }

    pub async fn transfer(&mut self, path: &Path) -> Result<()> {
        let mut source = tokio::fs::File::open(path)
            .await
            .map_err(|error| error.to_string())?;
        let mut buffer = vec![0; 64 * 1024];
        tokio::time::timeout(Duration::from_secs(180), async {
            loop {
                let read = source
                    .read(&mut buffer)
                    .await
                    .map_err(|error| error.to_string())?;
                if read == 0 {
                    break;
                }
                self.control
                    .send_input(Bytes::copy_from_slice(&buffer[..read]))
                    .await
                    .map_err(|error| error.code.to_string())?;
            }
            Ok::<_, String>(())
        })
        .await
        .map_err(|_| "offline bundle transfer exceeded its deadline")?
    }

    pub async fn stop(&mut self, seed: &Seed, label: &str) -> Result<()> {
        let receipt = self.command(json!({"op":"stop"}), "stopped").await?;
        self.control
            .eof()
            .await
            .map_err(|error| error.code.to_string())?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
        while self.event(deadline).await?.is_some() {}
        ensure(
            self.eof && self.ended == Some(ExitStatus::Code(0)),
            "guest controller did not finish normally",
        )?;
        save(
            &seed.root.join(format!("{label}-controller-cleanup.json")),
            &receipt,
        )
    }

    pub async fn expect_shutdown(&mut self) -> Result<()> {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while self.event(deadline).await?.is_some() {}
        ensure(self.eof, "old guest session survived its VM shutdown")
    }
}
