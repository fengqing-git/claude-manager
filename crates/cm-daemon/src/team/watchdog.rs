//! When a run takes its program for hung. Any output, on stdout or stderr, is progress: no run
//! ends for how long it took, only for going quiet.

use std::time::Duration;

use tokio::time::Instant;

/// When a run takes its program for hung.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Watchdog {
    /// Quiet between steps after which a helper is taken for hung, at the least.
    pub(crate) quiet_between: Duration,
    /// The same during a step, while a command or tool call has not answered yet. Builds,
    /// tests and commands waiting their turn on another machine's queue are quiet for long, and
    /// stopping one kills what it waits on: 45 minutes cut such waits short in a user's report.
    pub(crate) quiet_during: Duration,
    /// The longest any run may stay quiet, however long the quiet it came through.
    pub(crate) quiet_most: Duration,
}

impl Watchdog {
    const DEFAULT: Self = Self {
        quiet_between: Duration::from_secs(20 * 60),
        quiet_during: Duration::from_secs(3 * 60 * 60),
        quiet_most: Duration::from_secs(6 * 60 * 60),
    };
}

#[cfg(test)]
thread_local! {
    /// Shorter watchdogs for the runs a test starts on its own thread.
    pub(crate) static WATCHDOG: std::cell::Cell<Option<Watchdog>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn watchdog() -> Watchdog {
    #[cfg(test)]
    if let Some(watchdog) = WATCHDOG.with(std::cell::Cell::get) {
        return watchdog;
    }
    Watchdog::DEFAULT
}

/// How long a run's helper has been quiet, and the longest quiet it came through.
pub(crate) struct Quiet {
    since: Instant,
    longest: Duration,
}

impl Quiet {
    pub(crate) fn new() -> Self {
        Self {
            since: Instant::now(),
            longest: Duration::ZERO,
        }
    }

    /// The helper wrote something: the quiet before it is one the run came through.
    pub(crate) fn heard(&mut self) {
        let now = Instant::now();
        self.longest = self.longest.max(now.saturating_duration_since(self.since));
        self.since = now;
    }

    /// How long it may stay quiet after its last output: the least for where it is, or twice
    /// the longest quiet it came through when that is more (a task whose builds take 30
    /// minutes gets 60), never more than the most.
    pub(crate) fn limit(&self, watchdog: &Watchdog, is_mid_step: bool) -> Duration {
        let least = if is_mid_step {
            watchdog.quiet_during
        } else {
            watchdog.quiet_between
        };
        least
            .max(self.longest.saturating_mul(2))
            .min(watchdog.quiet_most)
    }

    /// When the helper counts as hung, quiet for `limit`.
    pub(crate) fn until(&self, limit: Duration) -> Instant {
        self.since + limit
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_secs(60);

    #[tokio::test(start_paused = true)]
    async fn the_quiet_allowed_grows_with_the_longest_quiet_the_run_came_through() {
        let watchdog = Watchdog::DEFAULT;
        let mut quiet = Quiet::new();
        assert_eq!(quiet.limit(&watchdog, false), 20 * MINUTE);
        assert_eq!(quiet.limit(&watchdog, true), 3 * 60 * MINUTE);
        tokio::time::advance(30 * MINUTE).await;
        quiet.heard();
        assert_eq!(
            quiet.limit(&watchdog, true),
            3 * 60 * MINUTE,
            "a step keeps its 3 hours"
        );
        assert_eq!(
            quiet.limit(&watchdog, false),
            60 * MINUTE,
            "twice the 30 minutes"
        );
        assert_eq!(quiet.until(60 * MINUTE), Instant::now() + 60 * MINUTE);
        // A shorter quiet afterwards does not lower it.
        tokio::time::advance(MINUTE).await;
        quiet.heard();
        assert_eq!(quiet.limit(&watchdog, false), 60 * MINUTE);
        tokio::time::advance(5 * 60 * MINUTE).await;
        quiet.heard();
        assert_eq!(
            quiet.limit(&watchdog, true),
            6 * 60 * MINUTE,
            "at most 6 hours"
        );
    }
}
