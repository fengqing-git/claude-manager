//! Whoever changes who is signed in to an account's agy takes turns, in the order in which they
//! were pressed.

use std::pin::Pin;
use std::sync::Arc;

use futures::FutureExt as _;
use tokio::sync::{Mutex, OwnedMutexGuard};
use tokio::task::unconstrained;

#[derive(Default)]
pub(super) struct Turns(Arc<Mutex<()>>);

/// Held for as long as it takes; the next one goes on once it is dropped.
pub(super) type Held = OwnedMutexGuard<()>;

/// A place among those that wait, which is there already before anybody awaits it.
pub(super) type Turn = Pin<Box<dyn Future<Output = Held> + Send>>;

impl Turns {
    /// The turn after everybody's who asked before.
    pub(super) fn next(&self) -> Turn {
        let mut turn = Box::pin(unconstrained(Arc::clone(&self.0).lock_owned()));
        // Only the first poll of a lock gives it its place.
        match turn.as_mut().now_or_never() {
            Some(held) => Box::pin(std::future::ready(held)),
            None => turn,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    async fn given<T>(whose: &str, turn: impl Future<Output = T>) -> T {
        let limit = Duration::from_secs(10);
        let given = tokio::time::timeout(limit, turn).await;
        given.unwrap_or_else(|_| panic!("the turn of the {whose} never came"))
    }

    #[tokio::test]
    async fn whoever_asked_first_has_the_first_turn_whenever_they_await_it() {
        let turns = Turns::default();
        let (first, second, third) = (turns.next(), turns.next(), turns.next());
        let third = tokio::spawn(third);
        let mut second = tokio::spawn(second);
        tokio::task::yield_now().await;
        assert!(
            (&mut second).now_or_never().is_none(),
            "the first has not begun"
        );
        let held = given("first", first).await;
        tokio::task::yield_now().await;
        assert!((&mut second).now_or_never().is_none());
        drop(held);
        let held = given("second", second).await.unwrap();
        assert!(!third.is_finished());
        drop(held);
        given("third", third).await.unwrap();
    }

    #[tokio::test]
    async fn a_turn_that_nobody_wants_any_more_keeps_nobody() {
        let turns = Turns::default();
        let (first, second, third) = (turns.next(), turns.next(), turns.next());
        drop(second);
        drop(first);
        drop(given("third", third).await);
    }
}
