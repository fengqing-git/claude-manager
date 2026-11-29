//! Samples a running account browser's memory once a second and carries out what
//! [`memory_guard`](super::memory_guard) decides.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use cm_model::InstanceId;
use cm_proto::{ApiError, ErrorCode, NoticeCode};
use tokio::sync::mpsc;
use tokio::time::{Instant, MissedTickBehavior};
use tokio_util::sync::CancellationToken;

use super::memory_guard::{Action, Guard, MINIMUM_LIMIT, Sample, limit_for};

const INTERVAL: Duration = Duration::from_secs(1);
/// The `reason` the app reads to explain a browser closed for using too much memory.
pub(super) const CLOSED_REASON: &str = "browser_memory_limit";

/// The browser's own processes, as one platform can see and end them.
pub(super) trait Processes: Send + 'static {
    /// Every live process of the browser with its memory now. Must not block: it runs on the
    /// runtime once a second.
    fn sample(&mut self) -> io::Result<Vec<Sample>>;
    /// Ends one renderer; `false` when it is not a live renderer of this browser.
    fn kill_renderer(&mut self, pid: u32) -> io::Result<bool>;
}

/// The watch's side of what it tells the session and, through it, the user.
pub(super) struct Reporter {
    closed: Arc<AtomicBool>,
    notices: mpsc::Sender<NoticeCode>,
}

/// The session's side: whether the watch closed the browser, and its notices until taken.
pub(super) struct Reports {
    closed: Arc<AtomicBool>,
    notices: Option<mpsc::Receiver<NoticeCode>>,
}

pub(super) fn reports() -> (Reporter, Reports) {
    let closed = Arc::new(AtomicBool::new(false));
    let (sender, receiver) = mpsc::channel(8);
    (
        Reporter {
            closed: Arc::clone(&closed),
            notices: sender,
        },
        Reports {
            closed,
            notices: Some(receiver),
        },
    )
}

impl Reporter {
    fn notify(&self, code: NoticeCode) {
        // Notices are rare and only informative; one that does not fit is dropped.
        let _ = self.notices.try_send(code);
    }
}

impl Reports {
    /// Set before the watch stops the browser, so the session can tell why it stopped.
    pub(super) fn closed_flag(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.closed)
    }

    pub(super) fn closed_reason(&self) -> Option<ApiError> {
        self.closed.load(Ordering::Acquire).then(closed_error)
    }

    pub(super) fn take_notices(&mut self) -> Option<mpsc::Receiver<NoticeCode>> {
        self.notices.take()
    }
}

/// The status error of a browser the watch closed; it is not a failure of the request.
pub(super) fn closed_error() -> ApiError {
    ApiError::new(
        ErrorCode::Cancelled,
        "the browser used too much memory and was closed to protect the computer; its data was kept",
    )
    .with_param("reason", CLOSED_REASON)
}

/// The limit for this computer, from its installed memory.
pub(super) fn limit() -> u64 {
    match cm_platform::physical_memory_bytes() {
        Ok(bytes) => limit_for(bytes),
        Err(error) => {
            tracing::warn!(%error, "could not read the installed memory; using the smallest browser memory limit");
            MINIMUM_LIMIT
        }
    }
}

/// Runs until `stop`, or until it closes the browser by cancelling `stop` itself.
pub(super) async fn watch(
    account: InstanceId,
    limit: u64,
    mut processes: impl Processes,
    stop: CancellationToken,
    reporter: Reporter,
) -> io::Result<()> {
    let mut guard = Guard::new(limit);
    let mut ticks = tokio::time::interval(INTERVAL);
    ticks.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut is_failing = false;
    loop {
        tokio::select! {
            biased;
            () = stop.cancelled() => return Ok(()),
            _ = ticks.tick() => {}
        }
        let samples = match processes.sample() {
            Ok(samples) => {
                is_failing = false;
                samples
            }
            Err(error) => {
                if !is_failing {
                    tracing::warn!(%account, %error, "could not measure the browser's memory");
                }
                is_failing = true;
                continue;
            }
        };
        let Some(verdict) = guard.decide(&samples, Instant::now()) else {
            continue;
        };
        let (total, largest) = (verdict.total, verdict.largest);
        let (role, largest_bytes) = (largest.role.name(), largest.bytes);
        let reason = match verdict.action {
            Action::Warn => {
                tracing::info!(%account, total, limit, role, largest = largest_bytes,
                    "browser is near its memory limit");
                reporter.notify(NoticeCode::BrowserMemoryWarning);
                continue;
            }
            Action::KillRenderer(pid) => {
                tracing::warn!(%account, total, limit, role, largest = largest_bytes, pid,
                    "browser is over its memory limit; ending its largest renderer");
                match processes.kill_renderer(pid) {
                    Ok(true) => {
                        reporter.notify(NoticeCode::BrowserMemoryPageStopped);
                        continue;
                    }
                    // It ended by itself between measuring and now: nothing to tell.
                    Ok(false) => continue,
                    Err(error) => {
                        tracing::warn!(%account, pid, %error, "could not end the renderer");
                        "renderer_kill_failed"
                    }
                }
            }
            Action::Close(reason) => reason.name(),
        };
        tracing::warn!(%account, total, limit, role, largest = largest_bytes, reason,
            "browser is over its memory limit; closing it");
        reporter.closed.store(true, Ordering::Release);
        reporter.notify(NoticeCode::BrowserMemoryClosed);
        stop.cancel();
        return Ok(());
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    use super::super::memory_guard::Role;
    use super::*;

    const GIB: u64 = 1 << 30;

    /// Plays back one list of samples per second, then stops the browser.
    struct Script {
        samples: VecDeque<Vec<Sample>>,
        kills: Arc<Mutex<Vec<u32>>>,
        kill_fails: bool,
        stop: CancellationToken,
    }

    impl Processes for Script {
        fn sample(&mut self) -> io::Result<Vec<Sample>> {
            let next = self.samples.pop_front();
            if next.is_none() {
                self.stop.cancel();
            }
            Ok(next.unwrap_or_default())
        }

        fn kill_renderer(&mut self, pid: u32) -> io::Result<bool> {
            if self.kill_fails {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            self.kills.lock().unwrap().push(pid);
            Ok(true)
        }
    }

    fn browser(renderer: u64, gpu: u64) -> Vec<Sample> {
        vec![
            Sample {
                pid: 10,
                role: Role::Main,
                bytes: GIB,
            },
            Sample {
                pid: 11,
                role: Role::Renderer,
                bytes: renderer * GIB,
            },
            Sample {
                pid: 12,
                role: Role::Gpu,
                bytes: gpu * GIB,
            },
        ]
    }

    struct Outcome {
        kills: Vec<u32>,
        notices: Vec<NoticeCode>,
        closed: Option<ApiError>,
        is_stopped: bool,
    }

    async fn run(samples: Vec<Vec<Sample>>, kill_fails: bool) -> Outcome {
        let stop = CancellationToken::new();
        let kills = Arc::new(Mutex::new(Vec::new()));
        let script = Script {
            samples: samples.into(),
            kills: Arc::clone(&kills),
            kill_fails,
            stop: stop.clone(),
        };
        let (reporter, mut reports) = reports();
        let mut receiver = reports.take_notices().unwrap();
        assert!(reports.take_notices().is_none());
        let account = InstanceId::generate();
        watch(account, 10 * GIB, script, stop.clone(), reporter)
            .await
            .unwrap();
        let mut notices = Vec::new();
        while let Some(code) = receiver.recv().await {
            notices.push(code);
        }
        let kills = kills.lock().unwrap().clone();
        Outcome {
            kills,
            notices,
            closed: reports.closed_reason(),
            is_stopped: stop.is_cancelled(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn warns_then_ends_the_largest_renderer_and_keeps_the_browser() {
        let outcome = run(
            vec![
                browser(6, 1),
                browser(7, 1),
                browser(9, 1),
                browser(0, 1),
                browser(0, 1),
            ],
            false,
        )
        .await;
        assert_eq!(outcome.kills, vec![11]);
        assert_eq!(
            outcome.notices,
            vec![
                NoticeCode::BrowserMemoryWarning,
                NoticeCode::BrowserMemoryPageStopped
            ]
        );
        assert_eq!(outcome.closed, None);
    }

    #[tokio::test(start_paused = true)]
    async fn closes_the_browser_when_the_gpu_is_the_largest() {
        let outcome = run(vec![browser(2, 9), browser(0, 0)], false).await;
        assert!(outcome.kills.is_empty());
        assert_eq!(outcome.notices, vec![NoticeCode::BrowserMemoryClosed]);
        let closed = outcome.closed.unwrap();
        assert_eq!(closed.code, ErrorCode::Cancelled);
        assert_eq!(closed.param("reason"), Some(CLOSED_REASON));
        assert!(outcome.is_stopped);
    }

    #[tokio::test(start_paused = true)]
    async fn closes_the_browser_when_a_renderer_cannot_be_ended() {
        let outcome = run(vec![browser(9, 1), browser(0, 0)], true).await;
        assert_eq!(outcome.notices, vec![NoticeCode::BrowserMemoryClosed]);
        assert!(outcome.closed.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn renderers_that_keep_growing_back_close_the_browser() {
        let mut samples = Vec::new();
        for _ in 0..4 {
            samples.push(browser(10, 1));
            samples.extend(std::iter::repeat_n(browser(1, 1), 5));
        }
        let outcome = run(samples, false).await;
        assert_eq!(outcome.kills, vec![11, 11, 11]);
        assert_eq!(
            outcome.notices,
            vec![
                NoticeCode::BrowserMemoryPageStopped,
                NoticeCode::BrowserMemoryPageStopped,
                NoticeCode::BrowserMemoryPageStopped,
                NoticeCode::BrowserMemoryClosed,
            ]
        );
        assert!(outcome.closed.is_some());
    }

    #[tokio::test(start_paused = true)]
    async fn ends_with_its_session_without_acting() {
        let outcome = run(vec![browser(1, 1)], false).await;
        assert!(outcome.kills.is_empty() && outcome.notices.is_empty());
        assert_eq!(outcome.closed, None);
    }
}
