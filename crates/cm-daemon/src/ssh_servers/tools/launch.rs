//! The lines that start, signal and end Claude's commands, for the server's platform: the
//! user's login shell on Unix (`quote`), Windows PowerShell on Windows (`windows`).

use bytes::Bytes;
use cm_ssh::Platform;

use super::{quote, windows};

/// A command line for the server, and what to send on its input before anything else.
#[derive(Debug)]
pub(super) struct Launch {
    pub(super) line: String,
    pub(super) stdin: Bytes,
}

/// What a started command's marker told about it: how to stop it later, for the platform it
/// started on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Leader {
    /// Unix: the process group its shell leads.
    Group(u32),
    /// Windows: PowerShell's pid and start time (a UTC FILETIME), so that a pid Windows has
    /// since given to another process is left alone.
    Windows { pid: u32, started: u64 },
}

pub(super) fn launch(
    platform: Platform,
    command: &str,
    cwd: Option<&str>,
    is_pty: bool,
) -> Result<Launch, String> {
    match platform {
        Platform::Unix => Ok(Launch {
            line: quote::wrapped(command, cwd),
            stdin: Bytes::new(),
        }),
        Platform::Windows => windows::wrapped(command, cwd, is_pty),
    }
}

/// Sends `signal` to the group (Unix) or ends the process tree (Windows).
pub(super) fn signal(leader: Leader, signal: &str) -> String {
    match leader {
        Leader::Group(group) => quote::kill(signal, group),
        Leader::Windows { pid, started } => windows::kill(pid, started),
    }
}

/// Ends what runs under `leader`: on Unix `TERM`, and `KILL` a moment later for what is left.
pub(super) fn end(leader: Leader, grace_seconds: u64) -> String {
    match leader {
        Leader::Group(group) => quote::end(group, grace_seconds),
        Leader::Windows { pid, started } => windows::kill(pid, started),
    }
}

/// Added to `run` and `job_start` answers, so a model that skipped `servers` learns it.
pub(super) fn shell_note(platform: Platform) -> Option<&'static str> {
    match platform {
        Platform::Unix => None,
        Platform::Windows => Some("powershell"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_servers_get_the_same_lines_as_before() {
        let launched = launch(Platform::Unix, "make", Some("/srv"), true).unwrap();
        assert_eq!(launched.line, quote::wrapped("make", Some("/srv")));
        assert!(launched.stdin.is_empty());
        // dash, Debian's and Ubuntu's /bin/sh, sends nothing for `kill -TERM -- -42`.
        assert_eq!(
            signal(Leader::Group(42), "TERM"),
            "exec /bin/sh -c 'kill -TERM -42'"
        );
        // The KILL used to follow an `exec` that had already replaced the login shell.
        assert_eq!(
            end(Leader::Group(42), 2),
            "exec /bin/sh -c 'kill -TERM -42 2>/dev/null; sleep 2; kill -KILL -42 2>/dev/null; true'"
        );
        assert_eq!(shell_note(Platform::Unix), None);
    }

    #[test]
    fn windows_servers_end_the_process_tree_for_every_signal() {
        let leader = Leader::Windows {
            pid: 7,
            started: 133,
        };
        for name in ["INT", "TERM", "KILL", "HUP"] {
            assert_eq!(signal(leader, name), windows::kill(7, 133));
        }
        assert_eq!(end(leader, 2), windows::kill(7, 133));
        assert_eq!(shell_note(Platform::Windows), Some("powershell"));
    }
}
