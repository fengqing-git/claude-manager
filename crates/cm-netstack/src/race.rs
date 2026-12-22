//! Attempts that overlap instead of waiting for one another, as in RFC 8305.

use std::future::Future;
use std::time::Duration;

use futures::StreamExt;
use futures::stream::FuturesUnordered;
use tokio::time::{Instant, sleep_until};

/// Starts the attempts in order and returns the first success. The next one starts when one
/// has failed, or when the latest has had its head start; those already running go on. The
/// last error when all fail, `None` when there is nothing to attempt.
pub(crate) async fn first_ok<F, T, E>(attempts: Vec<(F, Duration)>) -> Option<Result<T, E>>
where
    F: Future<Output = Result<T, E>>,
{
    let mut waiting = attempts.into_iter();
    let mut running = FuturesUnordered::new();
    let mut failed = None;
    loop {
        let mut next_at = Instant::now();
        if let Some((attempt, head_start)) = waiting.next() {
            running.push(attempt);
            next_at += head_start;
        }
        tokio::select! {
            biased;
            finished = running.next() => match finished {
                Some(Ok(value)) => return Some(Ok(value)),
                Some(Err(error)) => failed = Some(Err(error)),
                None => return failed,
            },
            () = sleep_until(next_at), if waiting.len() > 0 => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::time::sleep;

    use super::*;

    const HEAD_START: Duration = Duration::from_millis(250);

    async fn after(millis: u64, result: Result<u8, u8>) -> Result<u8, u8> {
        sleep(Duration::from_millis(millis)).await;
        result
    }

    /// What came of the attempts, and after how many milliseconds.
    async fn race(attempts: &[(u64, Result<u8, u8>)]) -> (Option<Result<u8, u8>>, u128) {
        let started = Instant::now();
        let attempts = attempts
            .iter()
            .map(|&(millis, result)| (after(millis, result), HEAD_START))
            .collect();
        let outcome = first_ok(attempts).await;
        (outcome, started.elapsed().as_millis())
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_attempt_costs_one_head_start_instead_of_its_whole_wait() {
        assert_eq!(
            race(&[(2000, Err(1)), (10, Ok(2))]).await,
            (Some(Ok(2)), 260)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn an_attempt_goes_on_after_the_next_one_has_started() {
        assert_eq!(
            race(&[(300, Ok(1)), (5000, Ok(2))]).await,
            (Some(Ok(1)), 300)
        );
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_starts_the_next_attempt_at_once() {
        assert_eq!(race(&[(20, Err(1)), (30, Ok(2))]).await, (Some(Ok(2)), 50));
    }

    #[tokio::test(start_paused = true)]
    async fn a_quick_success_starts_nothing_else() {
        let started = &std::cell::Cell::new(0);
        let attempts = [100, 100].map(|millis| {
            let attempt = async move {
                started.set(started.get() + 1);
                after(millis, Ok(1)).await
            };
            (attempt, HEAD_START)
        });
        assert_eq!(first_ok(Vec::from(attempts)).await, Some(Ok(1)));
        assert_eq!(started.get(), 1);
    }

    #[tokio::test(start_paused = true)]
    async fn the_last_error_is_reported_once_all_have_failed() {
        assert_eq!(
            race(&[(600, Err(1)), (20, Err(2))]).await,
            (Some(Err(1)), 600)
        );
        assert_eq!(race(&[]).await, (None, 0));
    }
}
