//! When a run counts as quiet. Nothing is ended for it (`docs/crew.md`〈執行〉): a build, or a
//! wait for another machine, can be silent for long, and ending the run would kill what it waits
//! on. 駕駛員 hears of each silence once. Any output, on stdout or stderr, ends a silence.

use std::time::Duration;

use tokio::time::Instant;

/// How long a run may put nothing out before that is told.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Patience {
    pub(crate) between_steps: Duration,
    /// While a command or tool call has not answered yet.
    pub(crate) during_step: Duration,
}

impl Patience {
    const DEFAULT: Self = Self {
        between_steps: Duration::from_mins(15),
        during_step: Duration::from_mins(45),
    };
}

/// How often a run says that something still comes.
const BEAT_EVERY: Duration = Duration::from_secs(30);

#[cfg(test)]
thread_local! {
    /// Shorter patience for the runs a test starts on its own thread.
    pub(crate) static PATIENCE: std::cell::Cell<Option<Patience>> = const { std::cell::Cell::new(None) };
}

pub(crate) fn patience() -> Patience {
    #[cfg(test)]
    if let Some(patience) = PATIENCE.with(std::cell::Cell::get) {
        return patience;
    }
    Patience::DEFAULT
}

/// Since when a run has put nothing out.
pub(crate) struct Quiet {
    since: Instant,
    is_told: bool,
    beat_at: Option<Instant>,
}

impl Quiet {
    pub(crate) fn new() -> Self {
        Self {
            since: Instant::now(),
            is_told: false,
            beat_at: None,
        }
    }

    /// Something came; `true` when it is time to say that something still does.
    pub(crate) fn heard(&mut self) -> bool {
        let now = Instant::now();
        self.since = now;
        self.is_told = false;
        let is_due = self.beat_at.is_none_or(|at| now >= at + BEAT_EVERY);
        if is_due {
            self.beat_at = Some(now);
        }
        is_due
    }

    /// When this silence is to be told; `None` once it was.
    pub(crate) fn tell_at(&self, patience: &Patience, is_mid_step: bool) -> Option<Instant> {
        let wait = if is_mid_step {
            patience.during_step
        } else {
            patience.between_steps
        };
        (!self.is_told).then(|| self.since + wait)
    }

    /// The silence is told; how many minutes it has lasted.
    pub(crate) fn tell(&mut self) -> u32 {
        self.is_told = true;
        u32::try_from(self.since.elapsed().as_secs() / 60).unwrap_or(u32::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINUTE: Duration = Duration::from_mins(1);

    #[tokio::test(start_paused = true)]
    async fn a_silence_is_told_once_and_a_longer_one_during_a_step() {
        let patience = Patience::DEFAULT;
        let mut quiet = Quiet::new();
        let started = Instant::now();
        assert_eq!(quiet.tell_at(&patience, false), Some(started + 15 * MINUTE));
        assert_eq!(quiet.tell_at(&patience, true), Some(started + 45 * MINUTE));
        tokio::time::advance(16 * MINUTE).await;
        assert_eq!(quiet.tell(), 16);
        assert_eq!(quiet.tell_at(&patience, false), None, "told once");
        assert!(quiet.heard(), "the first output is said");
        assert_eq!(
            quiet.tell_at(&patience, false),
            Some(Instant::now() + 15 * MINUTE),
            "the next silence is told again"
        );
        tokio::time::advance(Duration::from_secs(29)).await;
        assert!(!quiet.heard(), "twice a minute at most");
        tokio::time::advance(Duration::from_secs(1)).await;
        assert!(quiet.heard());
    }
}
