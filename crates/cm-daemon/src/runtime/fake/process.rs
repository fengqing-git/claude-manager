//! Process groups and exit statuses of session programs.

use cm_proto::{ExitStatus, Signal};
use nix::errno::Errno;
use nix::sys::signal::{self, killpg};
use nix::sys::wait::WaitStatus;
use nix::unistd::Pid;
use tokio::sync::mpsc;

use super::command::Unrunnable;
use crate::errors::Chain;
use crate::runtime::SessionOutput;

/// Sends `signal` to the session's process group, which the session program leads.
pub(super) fn signal_group(pid: u32, signal: signal::Signal) {
    let Ok(raw) = i32::try_from(pid) else {
        return;
    };
    match killpg(Pid::from_raw(raw), signal) {
        Ok(()) | Err(Errno::ESRCH) => {}
        Err(error) => tracing::warn!(pid, error = %Chain(&error), "could not signal a session"),
    }
}

/// Maps a forwarded protocol signal to the host's signal.
pub(super) fn host_signal(signal: Signal) -> Option<signal::Signal> {
    signal::Signal::try_from(signal.number()).ok()
}

pub(super) fn from_std(status: std::process::ExitStatus) -> ExitStatus {
    use std::os::unix::process::ExitStatusExt;
    match (status.code(), status.signal()) {
        (Some(code), _) => ExitStatus::Code(code),
        (None, Some(number)) => from_signal(number),
        (None, None) => ExitStatus::Code(255),
    }
}

pub(super) fn from_wait(status: WaitStatus) -> ExitStatus {
    match status {
        WaitStatus::Exited(_, code) => ExitStatus::Code(code),
        WaitStatus::Signaled(_, signal, _) => from_signal(signal as i32),
        _ => ExitStatus::Code(255),
    }
}

fn from_signal(number: i32) -> ExitStatus {
    Signal::from_number(number).map_or(ExitStatus::Code(128 + number), ExitStatus::Signal)
}

/// Ends a session whose program could not start, the way a shell would.
pub(super) async fn report_unrunnable(
    reason: Unrunnable,
    name: String,
    output: mpsc::Sender<SessionOutput>,
    is_terminal: bool,
) {
    let message = bytes::Bytes::from(reason.message(&name));
    // A terminal has a single output stream.
    let printed = if is_terminal {
        SessionOutput::Stdout(message)
    } else {
        SessionOutput::Stderr(message)
    };
    let _ = output.send(printed).await;
    let exit = ExitStatus::Code(reason.exit_code());
    let _ = output.send(SessionOutput::Exit(exit)).await;
}
