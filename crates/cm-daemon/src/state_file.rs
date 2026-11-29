//! `daemon-state.json`: how the previous daemon ended.

use std::io;
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::errors::Chain;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DaemonState {
    pub(crate) clean_shutdown: bool,
    /// It stopped running accounts because an update had replaced its program.
    #[serde(default)]
    pub(crate) stopped_for_update: bool,
}

/// How the previous daemon ended: `clean_shutdown` is false after a crash. A first run is not
/// a crash; an unreadable file is treated as one.
pub(crate) fn previous_run(path: &Path) -> DaemonState {
    let crashed = DaemonState::default();
    let text = match std::fs::read(path) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return DaemonState {
                clean_shutdown: true,
                ..DaemonState::default()
            };
        }
        Err(error) => {
            tracing::warn!(error = %Chain(&error), "could not read the daemon state");
            return crashed;
        }
    };
    serde_json::from_slice(&text).unwrap_or_else(|error| {
        tracing::warn!(error = %Chain(&error), "the daemon state is unreadable");
        crashed
    })
}

/// Pauses before each retry of a write that found the file busy, about 1.5 s in all.
const BUSY_RETRIES: [Duration; 6] = [
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(150),
    Duration::from_millis(250),
    Duration::from_millis(400),
    Duration::from_millis(550),
];

/// Replaces the file atomically. On Windows another program, such as a virus scanner looking
/// at the new file, can hold it open for a moment; the write is retried rather than failing,
/// which would make the next start report a crash that did not happen.
pub(crate) fn write(path: &Path, state: DaemonState) -> io::Result<()> {
    let json = serde_json::to_vec(&state).map_err(io::Error::other)?;
    let temporary = path.with_extension("json.tmp");
    retry_while_busy(
        || {
            std::fs::write(&temporary, &json)?;
            std::fs::rename(&temporary, path)
        },
        is_busy,
        std::thread::sleep,
    )
}

fn retry_while_busy(
    mut operation: impl FnMut() -> io::Result<()>,
    busy: impl Fn(&io::Error) -> bool,
    mut pause: impl FnMut(Duration),
) -> io::Result<()> {
    for delay in BUSY_RETRIES {
        match operation() {
            Err(error) if busy(&error) => pause(delay),
            result => return result,
        }
    }
    operation()
}

#[cfg(windows)]
fn is_busy(error: &io::Error) -> bool {
    use windows_sys::Win32::Foundation::{
        ERROR_ACCESS_DENIED, ERROR_LOCK_VIOLATION, ERROR_SHARING_VIOLATION,
    };
    matches!(
        error.raw_os_error().map(|code| code as u32),
        Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION | ERROR_LOCK_VIOLATION)
    )
}

#[cfg(not(windows))]
fn is_busy(_: &io::Error) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracks_clean_shutdowns() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("daemon-state.json");
        let clean = DaemonState {
            clean_shutdown: true,
            stopped_for_update: false,
        };
        assert_eq!(previous_run(&path), clean, "a first run is not a crash");
        write(&path, DaemonState::default()).unwrap();
        assert!(!previous_run(&path).clean_shutdown);
        write(&path, clean).unwrap();
        assert_eq!(previous_run(&path), clean);
        std::fs::write(&path, b"{").unwrap();
        assert!(!previous_run(&path).clean_shutdown);
    }

    #[test]
    fn remembers_accounts_stopped_for_an_update() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("daemon-state.json");
        let updated = DaemonState {
            clean_shutdown: true,
            stopped_for_update: true,
        };
        write(&path, updated).unwrap();
        assert_eq!(previous_run(&path), updated);
        // Written by a daemon from before the field.
        std::fs::write(&path, br#"{"cleanShutdown":true}"#).unwrap();
        assert!(!previous_run(&path).stopped_for_update);
    }

    fn busy() -> io::Error {
        io::Error::other("busy")
    }

    #[test]
    fn retries_a_busy_file_until_it_frees() {
        let mut attempts = 0;
        let mut pauses = Vec::new();
        let result = retry_while_busy(
            || {
                attempts += 1;
                if attempts < 3 { Err(busy()) } else { Ok(()) }
            },
            |error| error.to_string() == "busy",
            |delay| pauses.push(delay),
        );
        assert!(result.is_ok());
        assert_eq!(attempts, 3);
        assert_eq!(pauses, BUSY_RETRIES[..2]);
    }

    #[test]
    fn gives_up_on_a_file_that_stays_busy_and_never_retries_other_errors() {
        let mut attempts = 0;
        let result = retry_while_busy(
            || {
                attempts += 1;
                Err(busy())
            },
            |error| error.to_string() == "busy",
            |_| {},
        );
        assert_eq!(result.unwrap_err().to_string(), "busy");
        assert_eq!(attempts, BUSY_RETRIES.len() + 1);

        let mut attempts = 0;
        let result = retry_while_busy(
            || {
                attempts += 1;
                Err(io::ErrorKind::NotFound.into())
            },
            |error| error.to_string() == "busy",
            |_| panic!("an error that is not about a busy file is final"),
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(attempts, 1);
    }

    #[cfg(windows)]
    #[test]
    fn a_file_held_by_another_program_counts_as_busy() {
        assert!(is_busy(&io::Error::from_raw_os_error(32)));
        assert!(is_busy(&io::Error::from_raw_os_error(5)));
        assert!(!is_busy(&io::Error::from_raw_os_error(2)));
    }
}
