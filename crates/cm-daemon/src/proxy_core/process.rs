//! One proxy engine process: started with an empty environment and its configuration on
//! stdin, recorded so the next daemon stops it if this one dies, and killed when dropped.
//! What it prints (startup errors go to stdout) may repeat secrets from the configuration,
//! so it is only measured and classified, never logged.

use std::io;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Child;
use tokio::task::JoinHandle;
use zeroize::Zeroizing;

use crate::children::ChildRegistry;

/// Output kept per stream for classification; a startup error fits many times over.
const OUTPUT_KEPT: usize = 4096;
/// How long the output may stay open after the process ended.
const OUTPUT_GRACE: Duration = Duration::from_secs(1);

/// What the engine printed, without its words.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct Output {
    pub(super) bytes: usize,
    pub(super) kind: OutputKind,
}

impl Output {
    fn and(self, other: Self) -> Self {
        let kind = match (self.kind, other.kind) {
            (OutputKind::PortInUse, _) | (_, OutputKind::PortInUse) => OutputKind::PortInUse,
            (OutputKind::Other, _) | (_, OutputKind::Other) => OutputKind::Other,
            _ => OutputKind::Empty,
        };
        Self {
            bytes: self.bytes.saturating_add(other.bytes),
            kind,
        }
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) enum OutputKind {
    #[default]
    Empty,
    /// The inbound's port was taken in the meantime.
    PortInUse,
    /// Anything else, such as a configuration the program refused.
    Other,
}

impl OutputKind {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::PortInUse => "port_in_use",
            Self::Other => "other",
        }
    }
}

/// How a process ended.
#[derive(Debug)]
pub(super) struct Exit {
    pub(super) status: Option<ExitStatus>,
    pub(super) output: Output,
}

pub(super) struct Process {
    child: Child,
    pid: Option<u32>,
    children: Option<ChildRegistry>,
    output: Vec<JoinHandle<Output>>,
    is_reaped: bool,
}

impl Process {
    /// Starts `program run -c stdin:` and hands it `config`.
    pub(super) async fn spawn(
        program: &Path,
        config: &Zeroizing<String>,
        work_dir: &Path,
        children: Option<&ChildRegistry>,
    ) -> io::Result<Self> {
        let mut command = tokio::process::Command::new(program);
        command
            .args(["run", "-c", "stdin:"])
            .env_clear()
            .current_dir(work_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        if let Some(root) = std::env::var_os("SystemRoot") {
            command.env("SystemRoot", root);
        }
        #[cfg(unix)]
        command.process_group(0);
        let mut child = cm_platform::spawn_child(&mut command)?;
        let pid = child.id();
        if let (Some(pid), Some(children)) = (pid, children) {
            children.record(pid);
        }
        let mut output = Vec::with_capacity(2);
        if let Some(stdout) = child.stdout.take() {
            output.push(tokio::spawn(drain(stdout)));
        }
        if let Some(stderr) = child.stderr.take() {
            output.push(tokio::spawn(drain(stderr)));
        }
        let mut process = Self {
            child,
            pid,
            children: children.cloned(),
            output,
            is_reaped: false,
        };
        let Some(mut stdin) = process.child.stdin.take() else {
            return Err(io::Error::other("the proxy engine's input is missing"));
        };
        // The engine reads the whole configuration up to end of input before it starts.
        stdin.write_all(config.as_bytes()).await?;
        stdin.shutdown().await?;
        drop(stdin);
        Ok(process)
    }

    pub(super) fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// The exit, once the process has ended on its own; `None` while it runs.
    pub(super) async fn try_exit(&mut self) -> Option<Exit> {
        match self.child.try_wait() {
            Ok(Some(status)) => Some(self.reaped(Some(status)).await),
            Ok(None) => None,
            Err(_) => Some(self.reaped(None).await),
        }
    }

    /// Waits for the process to end on its own.
    pub(super) async fn exited(&mut self) -> Exit {
        let status = self.child.wait().await.ok();
        self.reaped(status).await
    }

    /// Kills the process and waits for it.
    pub(super) async fn stop(mut self) {
        self.kill();
        let status = self.child.wait().await.ok();
        self.reaped(status).await;
    }

    async fn reaped(&mut self, status: Option<ExitStatus>) -> Exit {
        self.is_reaped = true;
        self.forget();
        let mut output = Output::default();
        for task in std::mem::take(&mut self.output) {
            let drained = tokio::time::timeout(OUTPUT_GRACE, task)
                .await
                .ok()
                .and_then(Result::ok)
                .unwrap_or_default();
            output = output.and(drained);
        }
        Exit { status, output }
    }

    fn kill(&mut self) {
        #[cfg(unix)]
        if let Some(pid) = self.pid.and_then(|pid| i32::try_from(pid).ok())
            && !self.is_reaped
        {
            // Its own group: nothing it might have started outlives it.
            let _ = nix::sys::signal::killpg(
                nix::unistd::Pid::from_raw(pid),
                nix::sys::signal::Signal::SIGKILL,
            );
        }
        let _ = self.child.start_kill();
    }

    fn forget(&mut self) {
        if let (Some(pid), Some(children)) = (self.pid, self.children.take()) {
            children.forget(pid);
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        if !self.is_reaped {
            self.kill();
        }
        self.forget();
    }
}

/// Reads a stream to its end so the process never blocks on it, keeping a little for
/// [`classify`]; the kept bytes are wiped.
async fn drain(mut stream: impl tokio::io::AsyncRead + Unpin) -> Output {
    let mut kept = Zeroizing::new(Vec::with_capacity(OUTPUT_KEPT));
    let mut chunk = Zeroizing::new([0u8; 1024]);
    let mut bytes = 0usize;
    while let Ok(count) = stream.read(chunk.as_mut()).await {
        if count == 0 {
            break;
        }
        bytes = bytes.saturating_add(count);
        let room = OUTPUT_KEPT - kept.len();
        kept.extend_from_slice(&chunk[..count.min(room)]);
    }
    Output {
        bytes,
        kind: classify(&kept),
    }
}

fn classify(text: &[u8]) -> OutputKind {
    if text.is_empty() {
        return OutputKind::Empty;
    }
    let text = String::from_utf8_lossy(text);
    // Go on Unix, then Windows (WSAEADDRINUSE).
    let is_port_in_use = text.contains("address already in use")
        || text.contains("Only one usage of each socket address");
    if is_port_in_use {
        OutputKind::PortInUse
    } else {
        OutputKind::Other
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tells_a_taken_port_from_other_failures() {
        assert_eq!(classify(b""), OutputKind::Empty);
        assert_eq!(
            classify(b"Failed to start: app/proxyman/inbound: failed to listen TCP on 21080 > transport/internet: failed to listen on address: 127.0.0.1:21080 > listen tcp 127.0.0.1:21080: bind: address already in use\n"),
            OutputKind::PortInUse
        );
        assert_eq!(
            classify(b"Failed to start: listen tcp 127.0.0.1:21080: bind: Only one usage of each socket address (protocol/network address/port) is normally permitted.\n"),
            OutputKind::PortInUse
        );
        assert_eq!(
            classify(b"Failed to start: main: failed to load config files: [stdin:] > infra/conf: failed to build outbound config with tag proxy\n"),
            OutputKind::Other
        );
    }

    #[test]
    fn a_taken_port_on_either_stream_wins() {
        let banner = Output {
            bytes: 120,
            kind: OutputKind::Other,
        };
        let taken = Output {
            bytes: 80,
            kind: OutputKind::PortInUse,
        };
        assert_eq!(banner.and(taken).kind, OutputKind::PortInUse);
        assert_eq!(banner.and(taken).bytes, 200);
        assert_eq!(Output::default().and(banner).kind, OutputKind::Other);
        assert_eq!(
            Output::default().and(Output::default()).kind,
            OutputKind::Empty
        );
    }
}
