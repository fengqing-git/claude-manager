//! Who keeps an account busy: user sessions and explicit holds (e.g. a pin).
//! Internal SSH work never counts, so it cannot keep an idle VM alive.
//!
//! [`SessionOutput`] adds when user sessions last did anything, and which of them work on a task
//! until they exit, for handing memory back while open sessions are quiet (`memory_trim`);
//! stopping an idle account still needs no sessions.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use tokio::sync::{Notify, watch};
use tokio::time::Instant;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ActivityCounts {
    pub sessions: usize,
    pub holds: usize,
}

impl ActivityCounts {
    pub fn is_idle(&self) -> bool {
        self.sessions == 0 && self.holds == 0
    }
}

#[derive(Debug, Clone, Copy)]
enum Kind {
    Session,
    Hold,
}

pub(crate) struct Activity {
    counts: watch::Sender<ActivityCounts>,
    output: Arc<SessionOutput>,
}

impl Activity {
    pub(crate) fn new() -> Self {
        Self {
            counts: watch::Sender::new(ActivityCounts::default()),
            output: Arc::new(SessionOutput::new()),
        }
    }

    pub(crate) fn output(&self) -> Arc<SessionOutput> {
        Arc::clone(&self.output)
    }

    pub(crate) fn subscribe(&self) -> watch::Receiver<ActivityCounts> {
        self.counts.subscribe()
    }

    pub(crate) fn current(&self) -> ActivityCounts {
        *self.counts.borrow()
    }

    pub(crate) fn session(&self) -> ActivityGuard {
        ActivityGuard::acquire(self.counts.clone(), Kind::Session)
    }

    pub(crate) fn hold(&self) -> ActivityGuard {
        ActivityGuard::acquire(self.counts.clone(), Kind::Hold)
    }
}

/// Keeps the account from idling out until dropped.
#[derive(Debug)]
pub struct ActivityGuard {
    counts: watch::Sender<ActivityCounts>,
    kind: Kind,
}

impl ActivityGuard {
    fn acquire(counts: watch::Sender<ActivityCounts>, kind: Kind) -> Self {
        counts.send_modify(|counts| match kind {
            Kind::Session => counts.sessions += 1,
            Kind::Hold => counts.holds += 1,
        });
        Self { counts, kind }
    }
}

impl Drop for ActivityGuard {
    fn drop(&mut self) {
        let kind = self.kind;
        self.counts.send_modify(|counts| match kind {
            Kind::Session => counts.sessions -= 1,
            Kind::Hold => counts.holds -= 1,
        });
    }
}

/// When a user session last opened or sent output, how many sessions work on a task, and
/// whether memory is being handed back meanwhile. Output arrives in chunks many times a second,
/// so recording it is a store; only the first output after memory started going back wakes
/// anyone.
#[derive(Debug)]
pub(crate) struct SessionOutput {
    origin: Instant,
    /// Milliseconds after `origin`.
    last: AtomicU64,
    tasks: AtomicUsize,
    is_returning: AtomicBool,
    resumed: Notify,
}

impl SessionOutput {
    fn new() -> Self {
        Self {
            origin: Instant::now(),
            last: AtomicU64::new(0),
            tasks: AtomicUsize::new(0),
            is_returning: AtomicBool::new(false),
            resumed: Notify::new(),
        }
    }

    /// A session that works on a task until the guard drops, however long it stays silent (a
    /// headless Claude Code run between two messages, a long tool call). Its end counts as
    /// output, so the quiet wait starts there.
    pub(crate) fn task(self: &Arc<Self>) -> TaskGuard {
        self.tasks.fetch_add(1, Ordering::AcqRel);
        self.record();
        TaskGuard {
            output: Arc::clone(self),
        }
    }

    pub(crate) fn has_tasks(&self) -> bool {
        self.tasks.load(Ordering::Acquire) > 0
    }

    pub(crate) fn record(&self) {
        let now = u64::try_from(self.origin.elapsed().as_millis()).unwrap_or(u64::MAX);
        self.last.store(now, Ordering::Relaxed);
        if self.is_returning.swap(false, Ordering::AcqRel) {
            self.resumed.notify_one();
        }
    }

    pub(crate) fn last(&self) -> Instant {
        self.origin + Duration::from_millis(self.last.load(Ordering::Relaxed))
    }

    /// From now until the next output.
    pub(crate) fn start_returning(&self) {
        self.is_returning.store(true, Ordering::Release);
    }

    pub(crate) fn stop_returning(&self) {
        self.is_returning.store(false, Ordering::Release);
    }

    pub(crate) fn is_returning(&self) -> bool {
        self.is_returning.load(Ordering::Acquire)
    }

    /// Resolves at the first output after `start_returning`.
    pub(crate) async fn resumed(&self) {
        self.resumed.notified().await;
    }
}

#[derive(Debug)]
pub(crate) struct TaskGuard {
    output: Arc<SessionOutput>,
}

impl Drop for TaskGuard {
    fn drop(&mut self) {
        self.output.tasks.fetch_sub(1, Ordering::AcqRel);
        self.output.record();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guards_count_while_alive() {
        let activity = Activity::new();
        let counts = activity.subscribe();
        let session = activity.session();
        let hold = activity.hold();
        assert_eq!(
            *counts.borrow(),
            ActivityCounts {
                sessions: 1,
                holds: 1
            }
        );
        drop(session);
        assert_eq!(counts.borrow().sessions, 0);
        assert!(!counts.borrow().is_idle());
        drop(hold);
        assert!(counts.borrow().is_idle());
    }

    #[tokio::test]
    async fn output_after_memory_started_going_back_wakes_the_trimmer_once() {
        tokio::time::pause();
        let output = SessionOutput::new();
        tokio::time::advance(Duration::from_secs(5)).await;
        output.record();
        assert_eq!(output.last(), output.origin + Duration::from_secs(5));
        assert!(!output.is_returning());

        output.start_returning();
        let resumed = output.resumed();
        tokio::pin!(resumed);
        assert!(stays_pending(resumed.as_mut()).await);
        output.record();
        resumed.await;
        assert!(!output.is_returning());

        // Without a return under way, output wakes nobody.
        output.record();
        let again = output.resumed();
        tokio::pin!(again);
        assert!(stays_pending(again.as_mut()).await);
    }

    #[tokio::test]
    async fn a_task_counts_until_it_ends_and_its_end_is_output() {
        tokio::time::pause();
        let output = Arc::new(SessionOutput::new());
        assert!(!output.has_tasks());
        let first = output.task();
        let second = output.task();
        tokio::time::advance(Duration::from_secs(600)).await;
        drop(first);
        assert!(output.has_tasks(), "one task is still at work");
        assert_eq!(output.last(), output.origin + Duration::from_secs(600));
        tokio::time::advance(Duration::from_secs(60)).await;
        drop(second);
        assert!(!output.has_tasks());
        assert_eq!(
            output.last(),
            output.origin + Duration::from_secs(660),
            "the quiet wait starts when the last task ends"
        );
    }

    async fn stays_pending<F: std::future::Future + Unpin>(future: F) -> bool {
        tokio::time::timeout(Duration::from_millis(1), future)
            .await
            .is_err()
    }
}
