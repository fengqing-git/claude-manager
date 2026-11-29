use std::io;
use std::sync::{Mutex, MutexGuard};

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill};
use nix::sys::wait::{WaitPidFlag, WaitStatus, waitpid};
use nix::unistd::Pid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrowserExit {
    pub code: Option<i32>,
    pub signal: Option<i32>,
}

#[derive(Debug)]
pub struct BrowserChild {
    pid: Pid,
    state: Mutex<Option<BrowserExit>>,
}

impl BrowserChild {
    pub(super) fn new(pid: i32) -> Self {
        Self {
            pid: Pid::from_raw(pid),
            state: Mutex::new(None),
        }
    }

    pub fn id(&self) -> u32 {
        self.pid.as_raw() as u32
    }

    fn state(&self) -> MutexGuard<'_, Option<BrowserExit>> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn try_wait(&self) -> io::Result<Option<BrowserExit>> {
        self.poll(&mut self.state())
    }

    pub fn signal(&self, force: bool) -> io::Result<Option<BrowserExit>> {
        let mut state = self.state();
        if let Some(status) = self.poll(&mut state)? {
            return Ok(Some(status));
        }
        kill(
            self.pid,
            if force {
                Signal::SIGKILL
            } else {
                Signal::SIGTERM
            },
        )?;
        Ok(None)
    }

    fn poll(&self, state: &mut Option<BrowserExit>) -> io::Result<Option<BrowserExit>> {
        if state.is_some() {
            return Ok(*state);
        }
        let status = loop {
            match waitpid(self.pid, Some(WaitPidFlag::WNOHANG)) {
                Err(Errno::EINTR) => continue,
                result => break result?,
            }
        };
        *state = match status {
            WaitStatus::StillAlive => return Ok(None),
            WaitStatus::Exited(_, code) => Some(BrowserExit {
                code: Some(code),
                signal: None,
            }),
            WaitStatus::Signaled(_, signal, _) => Some(BrowserExit {
                code: None,
                signal: Some(signal as i32),
            }),
            _ => return Err(io::Error::other("unexpected browser child state")),
        };
        Ok(*state)
    }
}

impl Drop for BrowserChild {
    fn drop(&mut self) {
        let mut state = self.state();
        if !matches!(self.poll(&mut state), Ok(None)) {
            return;
        }
        let _ = kill(self.pid, Signal::SIGKILL);
        let pid = self.pid;
        if let Err(error) = std::thread::Builder::new()
            .name("cm-browser-reaper".into())
            .spawn(move || while let Err(Errno::EINTR) = waitpid(pid, None) {})
        {
            tracing::error!(%error, "could not reap an owned browser child");
        }
    }
}
