use std::path::Path;
use std::time::Duration;

use bytes::Bytes;
use cm_client::{Session, SessionControl, SessionEvent};
use cm_model::InstanceId;
use cm_proto::{AttachParams, ExitStatus, Program};
use serde_json::{Value, json};

use super::super::{Result, api_code, failed};
use super::config::ensure;
use super::daemon::Running;

pub(super) struct Guest {
    session: Session,
    control: SessionControl,
    bytes: Vec<u8>,
    exit: Option<ExitStatus>,
    pub ready: Value,
}

impl Guest {
    pub async fn start(
        daemon: &Running,
        id: InstanceId,
        project: &Path,
        nonce: &str,
    ) -> Result<Self> {
        let session = cm_client::attach(
            &daemon.connection(),
            AttachParams {
                instance: id.to_string(),
                program: Program::Shell {
                    argv: Some(vec![
                        "/usr/bin/python3".into(),
                        "-I".into(),
                        "-u".into(),
                        "-c".into(),
                        include_str!("bridge.py").into(),
                    ]),
                },
                cwd: project.to_string_lossy().into_owned(),
                tty: None,
                env: Default::default(),
                origin: "owned account-browser archive acceptance".into(),
                clipboard: false,
                sub_session: false,
            },
        )
        .await
        .map_err(api_code)?;
        let control = session.control();
        let mut guest = Self {
            session,
            control,
            bytes: Vec::new(),
            exit: None,
            ready: Value::Null,
        };
        let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
        loop {
            match guest.event(deadline).await? {
                Some(SessionEvent::Ready) => break,
                None => return Err(failed("guest_bridge_missing_ready")),
                _ => {}
            }
        }
        guest.send(json!({"nonce":nonce})).await?;
        guest.ready = guest.line("ready", Duration::from_secs(20)).await?;
        ensure(
            guest.ready["nonce"] == nonce
                && guest.ready["bootId"]
                    .as_str()
                    .is_some_and(|value| value.len() == 36),
            "guest_bridge_identity_mismatch",
        )?;
        Ok(guest)
    }

    async fn event(&mut self, deadline: tokio::time::Instant) -> Result<Option<SessionEvent>> {
        let event = tokio::time::timeout_at(deadline, self.session.next_event())
            .await
            .map_err(|_| failed("guest_bridge_timeout"))?;
        match &event {
            Some(SessionEvent::Stdout(bytes)) => {
                ensure(
                    self.bytes.len().saturating_add(bytes.len()) <= 4 * 1024 * 1024,
                    "guest_bridge_output_limit",
                )?;
                self.bytes.extend_from_slice(bytes);
            }
            Some(SessionEvent::Stderr(_)) => return Err(failed("guest_bridge_stderr")),
            Some(SessionEvent::Exit(status)) => self.exit = Some(*status),
            Some(SessionEvent::Failed(error)) => return Err(api_code(error.clone())),
            Some(SessionEvent::Clipboard(_)) => {
                return Err(failed("guest_bridge_clipboard_forbidden"));
            }
            _ => {}
        }
        Ok(event)
    }

    async fn send(&self, value: Value) -> Result<()> {
        let mut bytes = serde_json::to_vec(&value).map_err(|_| failed("guest_command_json"))?;
        ensure(bytes.len() <= 2 * 1024 * 1024, "guest_command_limit")?;
        bytes.push(b'\n');
        self.control
            .send_input(Bytes::from(bytes))
            .await
            .map_err(api_code)
    }

    async fn line(&mut self, stage: &str, timeout: Duration) -> Result<Value> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            if let Some(end) = self.bytes.iter().position(|byte| *byte == b'\n') {
                let line = self.bytes.drain(..=end).collect::<Vec<_>>();
                return reply(&line, stage);
            }
            ensure(
                self.event(deadline).await?.is_some(),
                "guest_bridge_early_eof",
            )?;
        }
    }

    pub async fn command(&mut self, command: Value, stage: &str) -> Result<Value> {
        self.send(command).await?;
        self.line(stage, Duration::from_secs(200)).await
    }

    pub async fn close(&mut self) -> Result<Value> {
        let receipt = self.command(json!({"op":"stop"}), "stopped").await?;
        self.control.eof().await.map_err(api_code)?;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while self.event(deadline).await?.is_some() {}
        ensure(
            self.exit == Some(ExitStatus::Code(0)),
            "guest_bridge_failed_exit",
        )?;
        ensure(
            receipt["bridge"]["exit"] == 0 && receipt["bridge"]["eof"] == true,
            "mcp_bridge_failed_exit",
        )?;
        Ok(receipt)
    }
}

fn fixed_error(value: &Value) -> Result<&str> {
    match value.as_str() {
        Some(
            code @ ("mcp_ended"
            | "mcp_invalid_frame"
            | "mcp_id_mismatch"
            | "mcp_response_timeout"
            | "mcp_notification_limit"
            | "mcp_close_failed"
            | "mcp_exit_timeout"
            | "mcp_pipe_closed"
            | "guest_input_invalid"
            | "guest_io_failed"
            | "guest_unexpected_error"),
        ) => Ok(code),
        _ => Err(failed("guest_bridge_error_invalid")),
    }
}

fn reply(line: &[u8], stage: &str) -> Result<Value> {
    let value: Value = serde_json::from_slice(line).map_err(|_| failed("guest_reply_json"))?;
    if value["stage"] == "error" {
        let code = fixed_error(&value["code"])?;
        if let Some(cleanup) = value.get("cleanupCode") {
            let cleanup = fixed_error(cleanup)?;
            eprintln!("owned_guest_bridge_failure={code} cleanup={cleanup}");
        }
        return Err(failed(code));
    }
    ensure(value["stage"] == stage, "guest_reply_stage_mismatch")?;
    Ok(value)
}

#[test]
fn guest_bridge_preserves_fixed_failure_codes_without_accepting_arbitrary_text() {
    for code in ["mcp_ended", "mcp_id_mismatch", "mcp_response_timeout"] {
        let line = serde_json::to_vec(&json!({"stage":"error","code":code})).unwrap();
        assert_eq!(reply(&line, "mcp"), Err(code.into()));
    }
    let primary = br#"{"stage":"error","code":"mcp_ended","cleanupCode":"mcp_close_failed"}"#;
    assert_eq!(reply(primary, "mcp"), Err("mcp_ended".into()));
    let secret = br#"{"stage":"error","code":"private token","kind":"ValueError"}"#;
    assert_eq!(
        reply(secret, "mcp"),
        Err("guest_bridge_error_invalid".into())
    );
    assert_eq!(
        reply(br#"{"stage":"connected"}"#, "mcp"),
        Err("guest_reply_stage_mismatch".into())
    );
    assert_eq!(
        reply(br#"{"stage":"mcp","message":{"result":{}}}"#, "mcp").unwrap()["stage"],
        "mcp"
    );
}
