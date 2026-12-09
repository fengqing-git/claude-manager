//! One renewal of the sign-in. The server forgets the refresh token held as it answers, so the
//! rotated sign-in is kept before anyone may use the tokens again, and the sign-in held is
//! never replaced without an answer. Its time limit counts the time asleep, and a computer
//! that slept before the answer came sends it again with the same refresh token once the
//! server answers: the answer was lost with the connection, and the server takes the token
//! back from its own device for a while.

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::OwnedMutexGuard;
use tokio::time::{Instant, MissedTickBehavior};
use zeroize::Zeroizing;

use super::client::{Call, Http};
use super::errors::ServerError;
use super::service::{Renewal, Tokens};
use super::session::{SessionStore, StoredSession};
use super::wake::{Wakefulness, WallClock};
use super::wire::AuthResult;

/// Access tokens are renewed this long before the server says they end.
const ACCESS_MARGIN: Duration = Duration::from_secs(30);
/// The most times one renewal goes out: each one after the first follows a sleep.
const MAX_SENDS: u32 = 3;
/// How often the time of day is held against the time awake while an answer is awaited.
const CLOCK_CHECK: Duration = Duration::from_secs(1);
/// More time of day than this beyond the time awake passed: the computer slept.
const SLEPT_MARGIN: Duration = Duration::from_secs(5);

pub(super) struct Exchange {
    pub(super) http: Http,
    pub(super) sessions: SessionStore,
    pub(super) wakefulness: Arc<Wakefulness>,
    pub(super) clock: WallClock,
    /// How long one send waits for its answer, asleep or not.
    pub(super) limit: Duration,
}

enum Sent {
    Answered(Result<AuthResult, ServerError>),
    Slept,
    TimedOut,
}

impl Exchange {
    /// Sends `call` (a renewal of `stored`) and keeps what it brings; holds `tokens` until then.
    pub(super) async fn run(
        self,
        call: Call,
        stored: StoredSession,
        renewal: Renewal,
        mut tokens: OwnedMutexGuard<Tokens>,
    ) -> Result<AuthResult, ServerError> {
        let mut sends = 0;
        let result = loop {
            sends += 1;
            match self.send(&call).await {
                Sent::Answered(result) => break result,
                Sent::TimedOut => {
                    break Err(ServerError::Unreachable(
                        "the renewal was not answered in time".into(),
                    ));
                }
                Sent::Slept if sends >= MAX_SENDS => {
                    break Err(ServerError::Unreachable(
                        "the computer kept sleeping through the renewal".into(),
                    ));
                }
                Sent::Slept => {
                    tracing::info!(
                        "the computer slept before the renewal was answered; sending it again"
                    );
                    if let Err(error) = self.wakefulness.settle(&self.http).await {
                        break Err(error);
                    }
                }
            }
        };
        if let Ok(result) = &result {
            keep(&self.sessions, &stored, renewal, &mut tokens, result).await;
        }
        result
    }

    async fn send(&self, call: &Call) -> Sent {
        let mut wakes = self.wakefulness.subscribe();
        let seen = wakes.borrow_and_update().wakes;
        let started = Instant::now();
        let started_at = (self.clock)();
        let request = self.http.json::<AuthResult>(call, None);
        tokio::pin!(request);
        let mut checks = tokio::time::interval(CLOCK_CHECK);
        checks.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                result = &mut request => return Sent::Answered(result),
                changed = wakes.changed() => {
                    if changed.is_err() {
                        return Sent::Answered(request.await);
                    }
                    if wakes.borrow_and_update().wakes != seen {
                        return Sent::Slept;
                    }
                }
                _ = checks.tick() => {
                    // A clock set back reads as no time passed; the request's own limit holds.
                    let passed = (self.clock)()
                        .duration_since(started_at)
                        .unwrap_or_default();
                    if passed > started.elapsed() + SLEPT_MARGIN {
                        // The wake went unheard, or the platform does not tell.
                        self.wakefulness.woke();
                        return Sent::Slept;
                    }
                    if passed >= self.limit {
                        return Sent::TimedOut;
                    }
                }
            }
        }
    }
}

/// Keeps the rotated sign-in a renewal brought, then its access token.
async fn keep(
    sessions: &SessionStore,
    stored: &StoredSession,
    renewal: Renewal,
    tokens: &mut Tokens,
    result: &AuthResult,
) {
    let rotated = stored.rotated(result.refresh_token.clone());
    tokens.stored = Some(rotated.clone());
    if renewal == Renewal::Kept {
        // Marked first, in case saving never finishes.
        tokens.is_unsaved = true;
        match sessions.save(&rotated).await {
            Ok(()) => tokens.is_unsaved = false,
            Err(error) => {
                tracing::error!(error = %crate::errors::Chain(&error), "could not save the renewed sign-in; trying again until the daemon stops");
            }
        }
    }
    let token = Zeroizing::new(result.access_token.clone());
    tokens.access = Some((token, access_deadline(result)));
}

/// When to stop using an access token, measured on the monotonic clock from the server's
/// own idea of how long it lasts.
pub(super) fn access_deadline(result: &AuthResult) -> Instant {
    let lasts = result
        .access_expires_at
        .duration_since(result.me.server_time);
    let lasts = if lasts.is_negative() {
        Duration::ZERO
    } else {
        lasts.unsigned_abs()
    };
    Instant::now() + lasts.saturating_sub(ACCESS_MARGIN)
}
