//! Descriptors the launcher hands over on the command line.
#![allow(unsafe_code)]

use std::os::fd::{FromRawFd, OwnedFd};

#[derive(Debug, Clone, Copy)]
pub(crate) enum Stdio {
    In,
    Out,
    Err,
}

/// Makes `fd` (the session's real stdin, stdout or stderr, saved by the launcher before it
/// pointed the standard ones away from the D-Bus daemon and the services it starts) this
/// process's standard descriptor again, and closes it so no child inherits it.
pub(crate) fn restore(fd: i32, stdio: Stdio) {
    if std::fs::symlink_metadata(format!("/proc/self/fd/{fd}")).is_err() {
        eprintln!("cm-desktop-display: descriptor {fd} for {stdio:?} is not open");
        return;
    }
    // SAFETY: the launcher opened `fd` for this program alone, nothing in this process has
    // used it yet (this runs before the session starts), it is open (checked above), and
    // from here on `owned` is its only owner.
    let owned = unsafe { OwnedFd::from_raw_fd(fd) };
    let result = match stdio {
        Stdio::In => rustix::stdio::dup2_stdin(&owned),
        Stdio::Out => rustix::stdio::dup2_stdout(&owned),
        Stdio::Err => rustix::stdio::dup2_stderr(&owned),
    };
    if let Err(error) = result {
        eprintln!("cm-desktop-display: could not restore {stdio:?}: {error}");
    }
}
