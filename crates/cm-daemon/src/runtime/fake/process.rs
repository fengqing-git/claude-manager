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

/// Kills the session's process group when dropped before its program was collected, so that no
/// program outlives the task following it, not even one dropped as the runtime ends, whose
/// program would otherwise go on and keep the runtime's waiter for it from ever returning.
pub(super) struct OrphanGuard {
    pid: Option<u32>,
}

impl OrphanGuard {
    pub(super) fn new(pid: u32) -> Self {
        Self { pid: Some(pid) }
    }

    /// The program exited and was collected: its pid may name another one soon.
    pub(super) fn collected(&mut self) {
        self.pid = None;
    }
}

impl Drop for OrphanGuard {
    fn drop(&mut self) {
        if let Some(pid) = self.pid.take() {
            signal_group(pid, signal::Signal::SIGKILL);
        }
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

#[cfg(test)]
mod tests {
    use std::os::unix::process::{CommandExt as _, ExitStatusExt as _};
    use std::process::{Child, Command};

    use super::*;

    /// A program that ignores its terminal's hangup, leading a group of its own.
    fn stubborn() -> Child {
        cm_platform::spawn_std_child(
            Command::new("/bin/sh")
                .args(["-c", "trap '' HUP; exec sleep 30"])
                .process_group(0),
        )
        .unwrap()
    }

    #[test]
    fn a_program_ends_with_a_guard_dropped_before_it_was_collected() {
        let mut child = stubborn();
        drop(OrphanGuard::new(child.id()));
        let status = child.wait().unwrap();
        assert_eq!(status.signal(), Some(signal::Signal::SIGKILL as i32));
    }

    #[test]
    fn a_collected_program_is_left_alone() {
        let mut child = stubborn();
        let mut guard = OrphanGuard::new(child.id());
        guard.collected();
        drop(guard);
        assert!(child.try_wait().unwrap().is_none(), "still running");
        child.kill().unwrap();
        child.wait().unwrap();
    }
}
