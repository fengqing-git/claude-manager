//! Connecting to the Windows runtime service. Windows restarts the service only after a failure:
//! one stopped on purpose leaves no pipe to connect to. Then the service is started once, as far
//! as this user may, and its pipe is waited for: one that failed comes back by itself a few
//! seconds later. When the pipe never shows up, the error says so in terms the app explains
//! (`VmError::RuntimeServiceStopped`).

use std::future::Future;
use std::io;
use std::time::Duration;

use crate::VmError;

const CONNECTING: &str = "connecting to privileged runtime service";
/// How long the pipe is waited for once the service was started, or could not be: Windows starts
/// a failed service again after 5 seconds (`service_policy.rs`), and a starting service checks
/// its files before it opens the pipe.
const PIPE_WAIT: Duration = Duration::from_secs(15);
const PIPE_POLL: Duration = Duration::from_millis(25);

/// Connects with `connect`. When the service's pipe is missing, starts the service with `start`,
/// once, then waits for the pipe; the real `start` fails with `PermissionDenied` for a user who
/// may not start it, without trying.
pub(super) async fn connect<T, C, CF, S, SF>(mut connect: C, start: S) -> Result<T, VmError>
where
    C: FnMut() -> CF,
    CF: Future<Output = io::Result<T>>,
    S: FnOnce() -> SF,
    SF: Future<Output = io::Result<()>>,
{
    match connect().await {
        Ok(connection) => return Ok(connection),
        Err(error) if is_missing(&error) => {
            tracing::info!(%error, "the runtime service is not running; starting it");
        }
        Err(error) => return Err(VmError::io(CONNECTING)(error)),
    }
    let refused = match start().await {
        Ok(()) => None,
        Err(error) => {
            tracing::info!(%error, "could not start the runtime service; waiting for its pipe");
            Some(error)
        }
    };
    let deadline = tokio::time::Instant::now() + PIPE_WAIT;
    loop {
        match connect().await {
            Ok(connection) => return Ok(connection),
            Err(error) if is_missing(&error) && tokio::time::Instant::now() < deadline => {
                tokio::time::sleep(PIPE_POLL).await;
            }
            Err(missing) if is_missing(&missing) => {
                return Err(match refused {
                    Some(source) => VmError::RuntimeServiceStopped {
                        stage: "starting it failed",
                        source,
                    },
                    None => VmError::RuntimeServiceStopped {
                        stage: "it started but opened no pipe",
                        source: missing,
                    },
                });
            }
            Err(error) => return Err(VmError::io(CONNECTING)(error)),
        }
    }
}

/// `ERROR_FILE_NOT_FOUND`: no pipe of that name, so no service listening.
fn is_missing(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    type Outcome = fn() -> io::Result<&'static str>;

    fn missing() -> io::Error {
        io::Error::from(io::ErrorKind::NotFound)
    }

    /// Connections that answer from `outcomes` in turn, the last one for good; counts them.
    fn connections<'a>(
        outcomes: &'a [Outcome],
        count: &'a Cell<usize>,
    ) -> impl FnMut() -> std::future::Ready<io::Result<&'static str>> + 'a {
        move || {
            let index = count.get().min(outcomes.len() - 1);
            count.set(count.get() + 1);
            std::future::ready(outcomes[index]())
        }
    }

    /// Connections that find no pipe until `delay` has passed, then connect; counts them.
    fn opening_after(
        delay: Duration,
        count: &Cell<usize>,
    ) -> impl FnMut() -> std::future::Ready<io::Result<&'static str>> + '_ {
        let opens = tokio::time::Instant::now() + delay;
        move || {
            count.set(count.get() + 1);
            std::future::ready(if tokio::time::Instant::now() < opens {
                Err(missing())
            } else {
                Ok("pipe")
            })
        }
    }

    fn refused() -> io::Result<()> {
        Err(io::Error::from(io::ErrorKind::PermissionDenied))
    }

    /// A start that answers `outcome` and counts how often it was asked.
    fn start(
        outcome: fn() -> io::Result<()>,
        count: &Cell<usize>,
    ) -> impl FnOnce() -> std::future::Ready<io::Result<()>> + '_ {
        move || {
            count.set(count.get() + 1);
            std::future::ready(outcome())
        }
    }

    #[tokio::test]
    async fn a_running_service_is_never_started() {
        let (connected, started) = (Cell::new(0), Cell::new(0));
        let outcome = connect(
            connections(&[|| Ok("pipe")], &connected),
            start(|| Ok(()), &started),
        )
        .await;
        assert_eq!(outcome.unwrap(), "pipe");
        assert_eq!((connected.get(), started.get()), (1, 0));
    }

    #[tokio::test]
    async fn a_missing_pipe_starts_the_service_once_then_connects() {
        let (connected, started) = (Cell::new(0), Cell::new(0));
        let outcome = connect(
            connections(&[|| Err(missing()), || Ok("pipe")], &connected),
            start(|| Ok(()), &started),
        )
        .await;
        assert_eq!(outcome.unwrap(), "pipe");
        assert_eq!((connected.get(), started.get()), (2, 1));
    }

    #[tokio::test(start_paused = true)]
    async fn a_refused_start_connects_once_windows_restarts_the_service() {
        let (connected, started) = (Cell::new(0), Cell::new(0));
        let outcome = connect(
            opening_after(Duration::from_secs(10), &connected),
            start(refused, &started),
        )
        .await;
        assert_eq!(outcome.unwrap(), "pipe");
        assert_eq!(started.get(), 1);
        assert!(connected.get() > 2, "it waits for the pipe a while");
    }

    #[tokio::test(start_paused = true)]
    async fn a_user_who_may_not_start_it_is_told_why_it_does_not_run() {
        let (connected, started) = (Cell::new(0), Cell::new(0));
        let began = tokio::time::Instant::now();
        let error = connect(
            connections(&[|| Err(missing())], &connected),
            start(refused, &started),
        )
        .await
        .unwrap_err();
        let waited = began.elapsed();
        assert_eq!(error.reason(), Some("windows_runtime_service_stopped"));
        assert!(
            error
                .to_string()
                .starts_with("the runtime service is not running: starting it failed"),
            "{error}"
        );
        let source = std::error::Error::source(&error)
            .and_then(|source| source.downcast_ref::<io::Error>())
            .map(io::Error::kind);
        assert_eq!(source, Some(io::ErrorKind::PermissionDenied));
        assert_eq!(started.get(), 1);
        assert!(
            (PIPE_WAIT..PIPE_WAIT + Duration::from_secs(1)).contains(&waited),
            "{waited:?}"
        );
    }

    #[tokio::test(start_paused = true)]
    async fn waiting_for_the_pipe_holds_nothing_else_up() {
        let (connected, started) = (Cell::new(0), Cell::new(0));
        let ticks = Cell::new(0);
        let other = async {
            for _ in 0..10 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                ticks.set(ticks.get() + 1);
            }
        };
        let (outcome, ()) = tokio::join!(
            connect(
                connections(&[|| Err(missing())], &connected),
                start(refused, &started),
            ),
            other,
        );
        assert!(outcome.is_err());
        assert_eq!(ticks.get(), 10);
    }

    #[tokio::test(start_paused = true)]
    async fn a_pipe_still_missing_after_the_start_is_not_started_again() {
        let (connected, started) = (Cell::new(0), Cell::new(0));
        let error = connect(
            connections(&[|| Err(missing())], &connected),
            start(|| Ok(()), &started),
        )
        .await
        .unwrap_err();
        assert_eq!(error.reason(), Some("windows_runtime_service_stopped"));
        assert_eq!(started.get(), 1);
        assert!(connected.get() > 2, "it waits for the pipe a while");
    }

    #[tokio::test(start_paused = true)]
    async fn a_pipe_that_opens_late_is_waited_for() {
        let (connected, started) = (Cell::new(0), Cell::new(0));
        let outcome = connect(
            connections(
                &[
                    || Err(missing()),
                    || Err(missing()),
                    || Err(missing()),
                    || Ok("pipe"),
                ],
                &connected,
            ),
            start(|| Ok(()), &started),
        )
        .await;
        assert_eq!(outcome.unwrap(), "pipe");
        assert_eq!((connected.get(), started.get()), (4, 1));
    }

    #[tokio::test]
    async fn other_failures_never_start_the_service() {
        let (connected, started) = (Cell::new(0), Cell::new(0));
        let error = connect(
            connections(
                &[|| Err(io::Error::from(io::ErrorKind::PermissionDenied))],
                &connected,
            ),
            start(|| Ok(()), &started),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(
                error,
                VmError::Io {
                    context: CONNECTING,
                    ..
                }
            ),
            "{error}"
        );
        assert_eq!(error.reason(), None);
        assert_eq!((connected.get(), started.get()), (1, 0));
    }

    #[tokio::test]
    async fn another_failure_after_the_start_is_reported_as_it_is() {
        let (connected, started) = (Cell::new(0), Cell::new(0));
        let error = connect(
            connections(
                &[
                    || Err(missing()),
                    || Err(io::Error::from(io::ErrorKind::PermissionDenied)),
                ],
                &connected,
            ),
            start(|| Ok(()), &started),
        )
        .await
        .unwrap_err();
        assert!(
            matches!(
                error,
                VmError::Io {
                    context: CONNECTING,
                    ..
                }
            ),
            "{error}"
        );
        assert_eq!((connected.get(), started.get()), (2, 1));
    }
}
