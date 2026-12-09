//! Renewing the sign-in around sleep. The server rotates the refresh token as it answers a
//! renewal, and ends the session when a token it replaced comes back too late. So no renewal
//! starts once the system said it is going to sleep, a renewal in flight gets the system's
//! grace for its answer, and after waking a renewal waits until the server answers at all.

use std::sync::Arc;
use std::time::{Duration, SystemTime};

use tokio::sync::watch;
use tokio::time::Instant;

use super::client::{Call, Http};
use super::errors::ServerError;
use super::service::Remote;

/// The time of day; tests turn it forward to stand for a sleep.
pub(crate) type WallClock = Arc<dyn Fn() -> SystemTime + Send + Sync>;

/// After waking, how long a renewal waits for the server before giving up for now.
const SETTLE_LIMIT: Duration = Duration::from_secs(30);
/// Between asks while the network comes back.
const PROBE_PAUSE: Duration = Duration::from_secs(2);
const PROBE_LIMIT: Duration = Duration::from_secs(5);
/// Public, tiny, and answered whatever version asks (the server's `docs/api.md`).
const PROBE_PATH: &str = "/healthz";
/// Within the platform's grace before sleep (one second).
const ANSWER_BEFORE_SLEEP: Duration = Duration::from_millis(900);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Phase {
    Awake,
    /// The system said it is going to sleep: nothing new is sent about the sign-in.
    Asleep,
    /// Back from sleep, and the server has not answered since.
    Waking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Wake {
    pub(super) phase: Phase,
    /// Counts the wakes, so that a renewal in flight hears of one.
    pub(super) wakes: u64,
}

pub(crate) struct Wakefulness {
    state: watch::Sender<Wake>,
}

impl Default for Wakefulness {
    fn default() -> Self {
        Self {
            state: watch::Sender::new(Wake {
                phase: Phase::Awake,
                wakes: 0,
            }),
        }
    }
}

impl Wakefulness {
    pub(super) fn will_sleep(&self) {
        self.state.send_modify(|wake| wake.phase = Phase::Asleep);
    }

    pub(super) fn woke(&self) {
        self.state.send_modify(|wake| {
            wake.phase = Phase::Waking;
            wake.wakes += 1;
        });
    }

    /// The server answered something: the network is back.
    pub(super) fn answered(&self) {
        self.state.send_if_modified(|wake| {
            let is_waking = wake.phase == Phase::Waking;
            if is_waking {
                wake.phase = Phase::Awake;
            }
            is_waking
        });
    }

    pub(super) fn subscribe(&self) -> watch::Receiver<Wake> {
        self.state.subscribe()
    }

    /// Returns once a renewal may go out: at once while awake; after waking, once the server
    /// answered something (asked here when nothing else did); never while the system goes to
    /// sleep.
    pub(super) async fn settle(&self, http: &Http) -> Result<(), ServerError> {
        let deadline = Instant::now() + SETTLE_LIMIT;
        let mut changes = self.state.subscribe();
        loop {
            match changes.borrow_and_update().phase {
                Phase::Awake => return Ok(()),
                Phase::Asleep => {
                    return Err(ServerError::Unreachable(
                        "the computer is going to sleep".into(),
                    ));
                }
                Phase::Waking => {}
            }
            let probe = Call::get(PROBE_PATH).timeout(PROBE_LIMIT);
            if !matches!(
                http.send(&probe, None).await,
                Err(ServerError::Unreachable(_))
            ) {
                self.answered();
                continue;
            }
            if Instant::now() + PROBE_PAUSE > deadline {
                return Err(ServerError::Unreachable(
                    "the server did not answer after waking".into(),
                ));
            }
            tokio::select! {
                () = tokio::time::sleep(PROBE_PAUSE) => {}
                // The sender lives as long as `self`.
                _ = changes.changed() => {}
            }
        }
    }
}

impl Remote {
    /// The system is going to sleep: no renewal starts until it wakes, and one in flight gets
    /// the system's grace for its answer (it holds the tokens until the answer is kept).
    pub(super) async fn will_sleep(&self) {
        self.wakefulness.will_sleep();
        if tokio::time::timeout(ANSWER_BEFORE_SLEEP, self.tokens.lock())
            .await
            .is_err()
        {
            tracing::info!("going to sleep during a renewal; it goes again after waking");
        }
    }

    pub(super) fn woke(&self) {
        self.wakefulness.woke();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_an_answer_after_waking_ends_the_wait() {
        let wakefulness = Wakefulness::default();
        let phase = |wakefulness: &Wakefulness| wakefulness.subscribe().borrow().phase;
        wakefulness.answered();
        assert_eq!(phase(&wakefulness), Phase::Awake);
        wakefulness.will_sleep();
        wakefulness.answered();
        assert_eq!(
            phase(&wakefulness),
            Phase::Asleep,
            "an answer to an old request"
        );
        wakefulness.woke();
        assert_eq!(phase(&wakefulness), Phase::Waking);
        assert_eq!(wakefulness.subscribe().borrow().wakes, 1);
        wakefulness.answered();
        assert_eq!(phase(&wakefulness), Phase::Awake);
    }
}
