//! Flow control for terminal output. The window acknowledges output once its terminal has
//! parsed it, and the session stops reading from the daemon while too much is still on its
//! way, so a flood slows the program down instead of piling up in memory.
//!
//! How much may be on its way follows how long it takes to come back: the limit shrinks while
//! output waits longer than `TARGET_DELAY` to be parsed, and grows while it holds reading back
//! and output is parsed quickly. An interrupt (Ctrl+C) then waits behind about that much
//! earlier output, however fast or slow the window parses.

use std::collections::VecDeque;
use std::time::Duration;

use tokio::time::Instant;

/// How long output may take from leaving for the window to being parsed there.
const TARGET_DELAY: Duration = Duration::from_millis(150);
/// The least that may be on its way: a batch, and some of the next.
const MIN_LIMIT: usize = 256 * 1024;
const MAX_LIMIT: usize = 8 * 1024 * 1024;
const INITIAL_LIMIT: usize = 1024 * 1024;

/// Output sent to the window that it has not yet acknowledged.
#[derive(Debug)]
pub(super) struct Credit {
    /// Bytes sent and acknowledged since the session started.
    sent: u64,
    acknowledged: u64,
    limit: usize,
    /// Where each message still on its way ends in the output, and when it left.
    on_the_way: VecDeque<(u64, Instant)>,
    /// Since when reading has waited for the window, while it does.
    full_since: Option<Instant>,
    /// How long reading has waited for the window in all.
    pub(super) stalled: Duration,
}

impl Default for Credit {
    fn default() -> Self {
        Self {
            sent: 0,
            acknowledged: 0,
            limit: INITIAL_LIMIT,
            on_the_way: VecDeque::new(),
            full_since: None,
            stalled: Duration::ZERO,
        }
    }
}

impl Credit {
    pub(super) fn sent(&mut self, bytes: usize) {
        self.sent = self.sent.saturating_add(bytes as u64);
        self.on_the_way.push_back((self.sent, Instant::now()));
        if !self.has_room() {
            self.full_since.get_or_insert_with(Instant::now);
        }
    }

    pub(super) fn acknowledged(&mut self, bytes: u32) {
        // A confused window can't acknowledge more than it was sent.
        self.acknowledged = self
            .acknowledged
            .saturating_add(u64::from(bytes))
            .min(self.sent);
        let mut newest = None;
        while let Some(&(end, left)) = self.on_the_way.front() {
            if end > self.acknowledged {
                break;
            }
            self.on_the_way.pop_front();
            newest = Some(left.elapsed());
        }
        if let Some(delay) = newest {
            self.adapt(delay);
        }
        if self.has_room()
            && let Some(since) = self.full_since.take()
        {
            self.stalled += since.elapsed();
        }
    }

    /// Whether more output may go out (the next message can go beyond the limit).
    pub(super) fn has_room(&self) -> bool {
        self.sent - self.acknowledged <= self.limit as u64
    }

    pub(super) fn limit(&self) -> usize {
        self.limit
    }

    fn adapt(&mut self, delay: Duration) {
        if delay > TARGET_DELAY {
            self.limit = (self.limit - self.limit / 4).max(MIN_LIMIT);
        } else if delay < TARGET_DELAY / 2 && self.full_since.is_some() {
            // Growing only helps while the limit is what holds reading back.
            self.limit = (self.limit + self.limit / 4).min(MAX_LIMIT);
        }
    }
}

/// How a session's output went, for the debug log: enough to tell a slow program from a
/// window that can't keep up.
pub(super) struct Traffic {
    started: Instant,
    bytes: u64,
    messages: u32,
}

impl Traffic {
    pub(super) fn new() -> Self {
        Self {
            started: Instant::now(),
            bytes: 0,
            messages: 0,
        }
    }

    pub(super) fn sent(&mut self, bytes: usize) {
        self.bytes = self.bytes.saturating_add(bytes as u64);
        self.messages = self.messages.saturating_add(1);
    }

    pub(super) fn report(&self, credit: &Credit) {
        if self.messages == 0 {
            return;
        }
        tracing::debug!(
            bytes = self.bytes,
            messages = self.messages,
            average_message = self.bytes / u64::from(self.messages),
            stalled_ms = credit.stalled.as_millis(),
            final_limit = credit.limit(),
            elapsed_ms = self.started.elapsed().as_millis(),
            "a terminal session ended"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BATCH: usize = 64 * 1024;

    /// Sends batches until the limit holds reading back; returns how many went out.
    fn fill(credit: &mut Credit) -> usize {
        let mut batches = 0;
        while credit.has_room() {
            credit.sent(BATCH);
            batches += 1;
        }
        batches
    }

    #[tokio::test(start_paused = true)]
    async fn pauses_beyond_the_limit_and_resumes_on_acknowledgements() {
        let mut credit = Credit::default();
        let batches = fill(&mut credit);
        assert_eq!(batches * BATCH, INITIAL_LIMIT + BATCH);
        assert!(!credit.has_room());
        credit.acknowledged(BATCH as u32);
        assert!(credit.has_room());
        // A confused window can't make room it wasn't given.
        credit.acknowledged(u32::MAX);
        assert_eq!(credit.sent, credit.acknowledged);
    }

    #[tokio::test(start_paused = true)]
    async fn shrinks_while_output_waits_too_long_to_be_parsed() {
        let mut credit = Credit::default();
        for _ in 0..20 {
            let batches = fill(&mut credit);
            tokio::time::advance(TARGET_DELAY * 2).await;
            for _ in 0..batches {
                credit.acknowledged(BATCH as u32);
            }
        }
        assert_eq!(credit.limit(), MIN_LIMIT);
    }

    #[tokio::test(start_paused = true)]
    async fn grows_while_it_holds_back_a_window_that_keeps_up() {
        let mut credit = Credit::default();
        for _ in 0..40 {
            let batches = fill(&mut credit);
            tokio::time::advance(TARGET_DELAY / 10).await;
            for _ in 0..batches {
                credit.acknowledged(BATCH as u32);
            }
        }
        assert_eq!(credit.limit(), MAX_LIMIT);
    }

    #[tokio::test(start_paused = true)]
    async fn stays_put_when_the_program_is_the_slow_part() {
        let mut credit = Credit::default();
        for _ in 0..40 {
            credit.sent(BATCH);
            tokio::time::advance(TARGET_DELAY / 10).await;
            credit.acknowledged(BATCH as u32);
        }
        assert_eq!(credit.limit(), INITIAL_LIMIT);
        assert_eq!(credit.stalled, Duration::ZERO);
    }
}
