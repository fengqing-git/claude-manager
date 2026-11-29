//! The engine's timers, each a deadline on tokio's clock that goes off once (`StartTimer` as
//! `sleep_until`); one the engine forgot meanwhile it ignores.

use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::time::Duration;

use cm_chat::conversation::TimerId;
use tokio::time::Instant;

#[derive(Default)]
pub(crate) struct Timers {
    waiting: BinaryHeap<Reverse<(Instant, TimerId)>>,
}

impl Timers {
    pub(crate) fn start(&mut self, timer: TimerId, after_ms: u64) {
        let at = Instant::now() + Duration::from_millis(after_ms);
        self.waiting.push(Reverse((at, timer)));
    }

    pub(crate) fn next(&self) -> Option<Instant> {
        self.waiting.peek().map(|Reverse((at, _))| *at)
    }

    /// The timers due by `now`, earliest first.
    pub(crate) fn due(&mut self, now: Instant) -> Vec<TimerId> {
        let mut due = Vec::new();
        while let Some(Reverse((at, timer))) = self.waiting.peek().copied()
            && at <= now
        {
            self.waiting.pop();
            due.push(timer);
        }
        due
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn go_off_once_in_the_order_they_are_due() {
        let mut timers = Timers::default();
        timers.start(TimerId(1), 300);
        timers.start(TimerId(2), 100);
        timers.start(TimerId(3), 100);
        let started = Instant::now();
        assert_eq!(timers.next(), Some(started + Duration::from_millis(100)));
        assert!(timers.due(Instant::now()).is_empty());
        tokio::time::sleep_until(timers.next().unwrap()).await;
        assert_eq!(timers.due(Instant::now()), [TimerId(2), TimerId(3)]);
        tokio::time::advance(Duration::from_millis(250)).await;
        assert_eq!(timers.due(Instant::now()), [TimerId(1)]);
        assert_eq!(timers.next(), None);
    }
}
