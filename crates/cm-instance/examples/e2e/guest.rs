//! Running commands inside Linux through the public session API.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::Context;
use cm_instance::{
    ExitStatus, InstanceRuntime, Pty, SessionCommand, SessionEvent, SessionHandle, SessionRequest,
};
use url::Url;

const COMMAND_TIMEOUT: Duration = Duration::from_secs(600);

pub struct Ran {
    pub stdout: String,
    pub stderr: String,
    pub status: ExitStatus,
}

/// `sh -c script` as the user, without a terminal.
pub async fn sh(runtime: &InstanceRuntime, script: &str) -> anyhow::Result<Ran> {
    exec(runtime, &["sh", "-c", script]).await
}

/// `sudo -n sh -c script`.
pub async fn root(runtime: &InstanceRuntime, script: &str) -> anyhow::Result<Ran> {
    exec(runtime, &["sudo", "-n", "sh", "-c", script]).await
}

pub async fn exec(runtime: &InstanceRuntime, argv: &[&str]) -> anyhow::Result<Ran> {
    let mut session = runtime
        .open_session(SessionRequest {
            cwd: "/".into(),
            command: SessionCommand::Exec(argv.iter().map(|word| (*word).to_owned()).collect()),
            pty: None,
            env: Vec::new(),
            is_task: false,
        })
        .await?;
    let (mut stdout, mut stderr) = (Vec::new(), Vec::new());
    let status = tokio::time::timeout(COMMAND_TIMEOUT, async {
        loop {
            match session.recv().await {
                Some(SessionEvent::Stdout(bytes)) => stdout.extend_from_slice(&bytes),
                Some(SessionEvent::Stderr(bytes)) => stderr.extend_from_slice(&bytes),
                Some(SessionEvent::OpenUrl(_) | SessionEvent::Clipboard(_) | SessionEvent::Eof) => {
                }
                Some(SessionEvent::Exit(status)) => return status,
                None => return ExitStatus::Lost,
            }
        }
    })
    .await
    .context("the command did not finish")?;
    Ok(Ran {
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
        status,
    })
}

/// A terminal session whose output is kept in memory (never printed).
pub struct Terminal {
    session: SessionHandle,
    pub output: Vec<u8>,
    pub urls: Vec<Url>,
    pub status: Option<ExitStatus>,
}

impl Terminal {
    pub async fn open(
        runtime: &InstanceRuntime,
        command: SessionCommand,
        cwd: PathBuf,
        size: (u32, u32),
    ) -> anyhow::Result<Self> {
        let session = runtime
            .open_session(SessionRequest {
                cwd,
                command,
                pty: Some(Pty {
                    term: "xterm-256color".into(),
                    cols: size.0,
                    rows: size.1,
                }),
                env: vec![("COLORTERM".into(), "truecolor".into())],
                is_task: false,
            })
            .await?;
        Ok(Self {
            session,
            output: Vec::new(),
            urls: Vec::new(),
            status: None,
        })
    }

    pub async fn send(&self, bytes: &[u8]) -> anyhow::Result<()> {
        self.session.input().write(bytes.to_vec()).await?;
        Ok(())
    }

    pub async fn resize(&self, cols: u32, rows: u32) -> anyhow::Result<()> {
        self.session.input().resize(cols, rows).await?;
        Ok(())
    }

    /// Collects events for `duration`, or until the session exits.
    pub async fn pump_for(&mut self, duration: Duration) {
        let _ = tokio::time::timeout(duration, self.pump_until_exit()).await;
    }

    /// Collects events until the session exits or `limit` passes.
    pub async fn wait_exit(&mut self, limit: Duration) -> Option<ExitStatus> {
        let _ = tokio::time::timeout(limit, self.pump_until_exit()).await;
        self.status.clone()
    }

    /// Waits until a login link arrives or `limit` passes.
    pub async fn wait_url(&mut self, limit: Duration) -> Option<Url> {
        let _ = tokio::time::timeout(limit, async {
            while self.urls.is_empty() && self.status.is_none() {
                if !self.next().await {
                    break;
                }
            }
        })
        .await;
        self.urls.first().cloned()
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.output).into_owned()
    }

    async fn pump_until_exit(&mut self) {
        while self.status.is_none() {
            if !self.next().await {
                break;
            }
        }
    }

    async fn next(&mut self) -> bool {
        match self.session.recv().await {
            Some(SessionEvent::Stdout(bytes) | SessionEvent::Stderr(bytes)) => {
                self.output.extend_from_slice(&bytes);
                true
            }
            Some(SessionEvent::OpenUrl(url)) => {
                self.urls.push(url);
                true
            }
            Some(SessionEvent::Clipboard(write)) => {
                self.output.extend_from_slice(&write.raw);
                true
            }
            Some(SessionEvent::Exit(status)) => {
                self.status = Some(status);
                false
            }
            Some(SessionEvent::Eof) => true,
            None => false,
        }
    }
}
