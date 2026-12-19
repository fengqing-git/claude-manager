//! What became of the background service when its connection was lost, for the line that says
//! so: from the connection alone, a crash, a kill and an orderly exit look the same. On Windows
//! the exit code comes through a query-only handle opened while connected; on the Mac only a
//! daemon this app started is its child, whose exit status cm-platform's reaper keeps, and of
//! any other (started by `cm`, or by an app that has quit since) only whether it still runs.

use std::fmt;
use std::time::Duration;

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

#[cfg(unix)]
use self::unix::Process;
#[cfg(windows)]
use self::windows::Process;

/// How long a lost connection waits for the daemon's process to end. A crash takes the process
/// down with the connection; one still running after this closed the connection itself.
const EXIT_WAIT: Duration = Duration::from_secs(2);

/// The daemon's process, watched from the moment of connecting, while it surely is the daemon.
pub(super) struct Watch(Process);

impl Watch {
    pub(super) fn open(pid: u32) -> Self {
        Self(Process::open(pid))
    }

    /// What became of it, after waiting up to [`EXIT_WAIT`] for it to end. Whatever the watch
    /// holds open is closed when it returns.
    pub(super) async fn fate(self) -> Fate {
        tokio::task::spawn_blocking(move || self.0.fate(EXIT_WAIT))
            .await
            .unwrap_or(Fate::Unknown)
    }
}

/// What became of the daemon whose connection was lost.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Fate {
    Exited(Exit),
    /// Still running: it closed the connection itself, or the connection broke.
    Running,
    /// Its process is gone, but how it ended is unknown: a daemon this app did not start.
    #[cfg_attr(windows, allow(dead_code))]
    Gone,
    /// Nothing could be learned about its process.
    Unknown,
    /// It runs on another computer, whose processes are not this one's.
    Remote,
}

impl fmt::Display for Fate {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Exited(exit) => write!(formatter, "exited with {exit}"),
            Self::Running => formatter.write_str("still running"),
            Self::Gone => formatter.write_str("gone, exit status unknown"),
            Self::Unknown => formatter.write_str("unknown"),
            Self::Remote => formatter.write_str("on another computer"),
        }
    }
}

/// How the daemon's process ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Exit {
    /// A Windows exit code: a crash ends with the exception's code, such as `0xC00000FD`.
    #[cfg_attr(not(windows), allow(dead_code))]
    Windows(u32),
    /// How a child of this app ended.
    #[cfg(unix)]
    Unix(cm_platform::ChildExit),
}

impl fmt::Display for Exit {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Windows(code) => {
                // Status codes read in hexadecimal, as Microsoft documents them.
                if code >= 0x4000_0000 {
                    write!(formatter, "{code:#010X}")?;
                } else {
                    write!(formatter, "{code}")?;
                }
                match windows_meaning(code) {
                    Some(meaning) => write!(formatter, " ({meaning})"),
                    None => Ok(()),
                }
            }
            #[cfg(unix)]
            Self::Unix(exit) => write!(formatter, "{exit}"),
        }
    }
}

/// What the Windows exit codes a crash or a kill leaves mean.
fn windows_meaning(code: u32) -> Option<&'static str> {
    Some(match code {
        // Rust's exit code after a panic on the main thread.
        101 => "panic",
        0xC000_0005 => "access violation",
        0xC000_00FD => "stack overflow",
        // `__fastfail`, which Rust's `abort` uses.
        0xC000_0409 => "abort",
        0xC000_0374 => "heap corruption",
        0xC000_0017 => "out of memory",
        0xC000_001D => "illegal instruction",
        0xC000_0135 => "missing DLL",
        0xC000_0142 => "DLL initialization failed",
        0xC000_013A => "Ctrl+C",
        // `DBG_TERMINATE_PROCESS`.
        0x4001_0004 => "terminated by the system",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_crash_codes_read_in_hexadecimal_with_what_they_mean() {
        let exited = |code| Fate::Exited(Exit::Windows(code)).to_string();
        assert_eq!(
            exited(0xC000_00FD),
            "exited with 0xC00000FD (stack overflow)"
        );
        assert_eq!(
            exited(0xC000_0005),
            "exited with 0xC0000005 (access violation)"
        );
        assert_eq!(exited(0xC000_0409), "exited with 0xC0000409 (abort)");
        assert_eq!(
            exited(0x4001_0004),
            "exited with 0x40010004 (terminated by the system)"
        );
        assert_eq!(exited(0xC000_0000), "exited with 0xC0000000");
    }

    #[test]
    fn ordinary_exit_codes_read_in_decimal() {
        let exited = |code| Fate::Exited(Exit::Windows(code)).to_string();
        assert_eq!(exited(0), "exited with 0");
        assert_eq!(exited(1), "exited with 1");
        assert_eq!(exited(101), "exited with 101 (panic)");
    }

    #[test]
    fn a_daemon_not_seen_to_exit_says_why() {
        assert_eq!(Fate::Running.to_string(), "still running");
        assert_eq!(Fate::Gone.to_string(), "gone, exit status unknown");
        assert_eq!(Fate::Unknown.to_string(), "unknown");
        assert_eq!(Fate::Remote.to_string(), "on another computer");
    }

    #[cfg(unix)]
    #[test]
    fn a_child_of_the_app_says_its_exit_status_or_signal() {
        use cm_platform::ChildExit;
        let exited = |exit| Fate::Exited(Exit::Unix(exit)).to_string();
        assert_eq!(exited(ChildExit::Code(1)), "exited with 1");
        assert_eq!(
            exited(ChildExit::Signal(9)),
            "exited with signal 9 (SIGKILL)"
        );
    }
}
