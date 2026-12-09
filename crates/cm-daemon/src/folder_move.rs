//! Moving a folder that Windows may hold on to for a moment. Windows refuses to move a folder
//! while anything in it is open, and things let go of their files a little after they are
//! done with them: a program that just exited, an antivirus scan, a read that was under way.

use std::io;
use std::path::Path;
use std::time::Duration;

/// The waits between tries, about five seconds in all.
const PAUSES: [Duration; 8] = [
    Duration::from_millis(50),
    Duration::from_millis(100),
    Duration::from_millis(200),
    Duration::from_millis(400),
    Duration::from_millis(700),
    Duration::from_millis(1000),
    Duration::from_millis(1200),
    Duration::from_millis(1200),
];

/// Renames `from` to `to`, trying again for a few seconds while Windows says something in
/// `from` is still open. Blocking.
pub(crate) fn rename_when_free(from: &Path, to: &Path) -> io::Result<()> {
    retry_while_busy(
        || std::fs::rename(from, to),
        is_busy,
        &PAUSES,
        std::thread::sleep,
    )
}

fn retry_while_busy(
    mut attempt: impl FnMut() -> io::Result<()>,
    is_busy: impl Fn(&io::Error) -> bool,
    pauses: &[Duration],
    mut sleep: impl FnMut(Duration),
) -> io::Result<()> {
    let mut waits = pauses.iter();
    let mut waited = Duration::ZERO;
    loop {
        match attempt() {
            Err(error) if is_busy(&error) => match waits.next() {
                Some(pause) => {
                    sleep(*pause);
                    waited += *pause;
                }
                None => return Err(error),
            },
            Ok(()) if !waited.is_zero() => {
                let waited_ms = u64::try_from(waited.as_millis()).unwrap_or(u64::MAX);
                tracing::info!(waited_ms, "moved a folder once Windows let go of it");
                return Ok(());
            }
            outcome => return outcome,
        }
    }
}

/// How Windows refuses to move a folder while something in it (`ERROR_ACCESS_DENIED`) or the
/// folder itself (`ERROR_SHARING_VIOLATION`) is open.
#[cfg(windows)]
fn is_busy(error: &io::Error) -> bool {
    use windows_sys::Win32::Foundation::{ERROR_ACCESS_DENIED, ERROR_SHARING_VIOLATION};

    matches!(
        error
            .raw_os_error()
            .and_then(|code| u32::try_from(code).ok()),
        Some(ERROR_ACCESS_DENIED | ERROR_SHARING_VIOLATION)
    )
}

/// Elsewhere an open file never keeps a folder from moving.
#[cfg(not(windows))]
fn is_busy(_error: &io::Error) -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy() -> io::Error {
        io::Error::new(io::ErrorKind::PermissionDenied, "busy")
    }

    fn is_test_busy(error: &io::Error) -> bool {
        error.kind() == io::ErrorKind::PermissionDenied
    }

    #[test]
    fn tries_again_while_busy_and_moves_once_let_go() {
        let mut outcomes = vec![Err(busy()), Err(busy()), Ok(())].into_iter();
        let mut slept = Vec::new();

        let moved = retry_while_busy(
            || outcomes.next().unwrap(),
            is_test_busy,
            &PAUSES,
            |pause| slept.push(pause),
        );

        assert!(moved.is_ok());
        assert_eq!(slept, PAUSES[..2].to_vec());
    }

    #[test]
    fn gives_up_with_the_last_refusal_after_the_last_wait() {
        let mut tries = 0;
        let mut slept = Vec::new();

        let moved = retry_while_busy(
            || {
                tries += 1;
                Err(busy())
            },
            is_test_busy,
            &PAUSES,
            |pause| slept.push(pause),
        );

        assert_eq!(moved.unwrap_err().kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(tries, PAUSES.len() + 1);
        assert_eq!(slept, PAUSES.to_vec());
        let total: Duration = PAUSES.iter().sum();
        assert!(total <= Duration::from_secs(5), "waits {total:?} in all");
    }

    #[test]
    fn other_failures_end_at_once() {
        let mut tries = 0;

        let moved = retry_while_busy(
            || {
                tries += 1;
                Err(io::Error::from(io::ErrorKind::NotFound))
            },
            is_test_busy,
            &PAUSES,
            |_| panic!("waited for a failure that will not pass"),
        );

        assert_eq!(moved.unwrap_err().kind(), io::ErrorKind::NotFound);
        assert_eq!(tries, 1);
    }

    #[cfg(not(windows))]
    #[test]
    fn nothing_is_busy_outside_windows() {
        assert!(!is_busy(&io::Error::from_raw_os_error(libc::EACCES)));
        assert!(!is_busy(&io::Error::from_raw_os_error(libc::EBUSY)));
    }

    #[cfg(windows)]
    #[test]
    fn access_denied_and_sharing_violations_are_busy() {
        assert!(is_busy(&io::Error::from_raw_os_error(5)));
        assert!(is_busy(&io::Error::from_raw_os_error(32)));
        assert!(!is_busy(&io::Error::from_raw_os_error(2)));
    }

    #[cfg(windows)]
    #[test]
    fn a_folder_with_an_open_file_moves_once_the_file_is_closed() {
        let directory = tempfile::tempdir().unwrap();
        let account = directory.path().join("account");
        std::fs::create_dir_all(&account).unwrap();
        let mut open = Some(std::fs::File::create(account.join("held.log")).unwrap());
        let trashed = directory.path().join("trashed");
        let mut refusals = 0;

        let moved = retry_while_busy(
            || {
                let outcome = std::fs::rename(&account, &trashed);
                if outcome.is_err() {
                    refusals += 1;
                    drop(open.take());
                }
                outcome
            },
            is_busy,
            &PAUSES,
            |_| {},
        );

        moved.unwrap();
        assert_eq!(refusals, 1, "refused while the file was open");
        assert!(trashed.join("held.log").exists());
        assert!(!account.exists());
    }
}
