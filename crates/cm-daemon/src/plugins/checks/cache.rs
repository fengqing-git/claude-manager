//! Answers every plugin shares for a while: some methods run programs or walk the disk each
//! time they are asked, and plugins asking again and again must not make the computer do it
//! again and again. Only plugins' calls come here; the app's always get a fresh answer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_plugin_channel::ApiError;
use serde_json::Value;
use tokio::sync::OnceCell;
use tokio::time::Instant;

/// How long plugins get the same answer.
pub(crate) const KEPT_FOR: Duration = Duration::from_secs(60);

type Answer = Result<Value, ApiError>;

/// An answer once it came, with when it did.
type Slot = Arc<OnceCell<(Instant, Answer)>>;

/// What the daemon's plugins share.
#[derive(Default)]
pub(crate) struct Shared {
    answers: Mutex<HashMap<&'static str, Slot>>,
}

impl Shared {
    /// The answer to `method` given less than [`KEPT_FOR`] ago, else the one `ask` gives. While
    /// one is being asked for, everyone waits for it: one runs at a time. A failure is not kept.
    pub(super) async fn answer(
        &self,
        method: &'static str,
        ask: impl Future<Output = Answer>,
    ) -> Answer {
        let slot = {
            let mut answers = self.answers.lock().unwrap_or_else(PoisonError::into_inner);
            let now = Instant::now();
            let is_usable = answers.get(method).is_some_and(|slot| match slot.get() {
                None => true,
                Some((at, Ok(_))) => now.duration_since(*at) < KEPT_FOR,
                Some((_, Err(_))) => false,
            });
            if !is_usable {
                answers.insert(method, Slot::default());
            }
            answers.get(method).cloned().unwrap_or_default()
        };
        let (_, answer) = slot
            .get_or_init(|| async {
                let answer = ask.await;
                (Instant::now(), answer)
            })
            .await;
        answer.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use serde_json::json;

    use super::*;

    #[tokio::test(start_paused = true)]
    async fn one_answer_serves_everyone_for_a_minute() {
        let shared = Shared::default();
        let asked = AtomicUsize::new(0);
        let ask = || async {
            let n = asked.fetch_add(1, Ordering::SeqCst);
            tokio::time::sleep(Duration::from_secs(2)).await;
            Ok(json!(n))
        };
        let (first, second) = tokio::join!(shared.answer("m", ask()), shared.answer("m", ask()));
        assert_eq!((first.unwrap(), second.unwrap()), (json!(0), json!(0)));
        tokio::time::advance(KEPT_FOR - Duration::from_secs(1)).await;
        assert_eq!(shared.answer("m", ask()).await.unwrap(), json!(0));
        assert_eq!(shared.answer("other", ask()).await.unwrap(), json!(1));
        tokio::time::advance(Duration::from_secs(1)).await;
        assert_eq!(shared.answer("m", ask()).await.unwrap(), json!(2));
        assert_eq!(asked.load(Ordering::SeqCst), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn a_failure_is_asked_again() {
        let shared = Shared::default();
        let failed = shared
            .answer("m", async { Err(ApiError::unavailable("busy")) })
            .await;
        assert!(failed.is_err());
        let answered = shared.answer("m", async { Ok(json!(1)) }).await;
        assert_eq!(answered.unwrap(), json!(1));
    }
}
