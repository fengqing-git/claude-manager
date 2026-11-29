//! When a run takes its helper for gone or hung (`docs/delegation.md`〈執行迴圈的看門狗〉),
//! and what the next run of a helper that went quiet reads first. Any output, on stdout or
//! stderr, is progress: no run ends for how long it took, only for going quiet.

use std::time::Duration;

use tokio::time::Instant;

/// When a run takes its helper for gone or hung.
#[derive(Debug, Clone, Copy)]
pub(super) struct Watchdog {
    /// How long a program that reported (and whose input closed) may take to end by itself.
    pub(super) report_exit: Duration,
    /// How long a run waits for its output to end once the helper's account stopped under it.
    pub(super) account_gone: Duration,
    /// How often an account run checks that its helper's Linux is the one it started in.
    pub(super) liveness_every: Duration,
    /// Quiet between steps after which a helper is taken for hung, at the least.
    pub(super) quiet_between: Duration,
    /// The same during a step, while a command or tool call has not answered yet. Builds,
    /// tests and commands waiting their turn on another machine's queue are quiet for long, and
    /// stopping one kills what it waits on: 45 minutes cut such waits short in a user's report.
    pub(super) quiet_during: Duration,
    /// The longest any run may stay quiet, however long the quiet it came through.
    pub(super) quiet_most: Duration,
}

impl Watchdog {
    const DEFAULT: Self = Self {
        report_exit: Duration::from_secs(120),
        account_gone: Duration::from_secs(30),
        liveness_every: Duration::from_secs(30),
        quiet_between: Duration::from_secs(20 * 60),
        quiet_during: Duration::from_secs(3 * 60 * 60),
        quiet_most: Duration::from_secs(6 * 60 * 60),
    };
}

#[cfg(test)]
thread_local! {
    /// Shorter watchdogs for the runs a test starts on its own thread.
    pub(super) static WATCHDOG: std::cell::Cell<Option<Watchdog>> = const { std::cell::Cell::new(None) };
}

pub(super) fn watchdog() -> Watchdog {
    #[cfg(test)]
    if let Some(watchdog) = WATCHDOG.with(std::cell::Cell::get) {
        return watchdog;
    }
    Watchdog::DEFAULT
}

/// How long a run's helper has been quiet, and the longest quiet it came through.
pub(super) struct Quiet {
    since: Instant,
    longest: Duration,
}

impl Quiet {
    pub(super) fn new() -> Self {
        Self {
            since: Instant::now(),
            longest: Duration::ZERO,
        }
    }

    /// The helper wrote something: the quiet before it is one the run came through.
    pub(super) fn heard(&mut self) {
        let now = Instant::now();
        self.longest = self.longest.max(now.saturating_duration_since(self.since));
        self.since = now;
    }

    /// How long it may stay quiet after its last output: the least for where it is, or twice
    /// the longest quiet it came through when that is more (a task whose builds take 30
    /// minutes gets 60), never more than the most.
    pub(super) fn limit(&self, watchdog: &Watchdog, is_mid_step: bool) -> Duration {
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
    pub(super) fn until(&self, limit: Duration) -> Instant {
        self.since + limit
    }
}

/// How the message that follows a run stopped for going quiet starts.
pub(super) const CHECK_IN: &str = "[Progress check from Claude Manager]";

/// What the helper reads when its task goes on after a run stopped for going quiet for
/// `minutes`, during `step` (`None`: between steps). It knows its task best, so it checks.
pub(super) fn check_in(minutes: u64, step: Option<&str>) -> String {
    let (when, what) = match step {
        Some(step) => (
            format!("while the step \"{step}\" ran"),
            "that step".to_owned(),
        ),
        None => ("between steps".to_owned(), "your last step".to_owned()),
    };
    let plural = if minutes == 1 { "" } else { "s" };
    format!(
        "{CHECK_IN}\n\nYou showed no output for {minutes} minute{plural} {when}, so Claude \
         Manager stopped your run. First check where things stand: whether {what} finished, \
         hung, or left processes or files half done. Then continue the task.\n\nRun anything \
         that takes long in the background and check on it from time to time, so that your \
         progress keeps showing."
    )
}

/// What the next run starts with: the check-in, then any message that waited already.
pub(super) fn with_check_in(pending: Option<String>, minutes: u64, step: Option<&str>) -> String {
    let check_in = check_in(minutes, step);
    match pending {
        Some(pending) => format!("{check_in}\n\n{pending}"),
        None => check_in,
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

    #[test]
    fn the_check_in_says_how_long_and_where_and_what_to_do() {
        let during = check_in(45, Some("Bash cargo test"));
        assert!(during.starts_with(CHECK_IN), "{during}");
        assert!(
            during.contains("no output for 45 minutes while the step \"Bash cargo test\" ran"),
            "{during}"
        );
        assert!(
            during.contains("whether that step finished, hung"),
            "{during}"
        );
        assert!(during.contains("in the background"), "{during}");
        let between = check_in(20, None);
        assert!(between.contains("20 minutes between steps"), "{between}");
        assert!(
            between.contains("whether your last step finished"),
            "{between}"
        );
        assert_eq!(
            with_check_in(Some("Also fix b.rs".into()), 20, None),
            format!("{between}\n\nAlso fix b.rs")
        );
    }
}
