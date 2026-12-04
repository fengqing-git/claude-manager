//! Answers kept by a request's key: a phone that sends a request again with the key it sent
//! before, because the answer was lost on the way, gets the first answer back within the hour
//! and nothing is done a second time (`chat.resume`, `account.stop`). The same request twice at
//! once waits for the first. The work runs in a task of its own, so that a session that ends
//! before it answers (the usual way an answer is lost) still leaves the answer for the resend.
//! A refusal is not kept: nothing was done, and the next try asks again. A key names one thing:
//! where a request says what it is about, the key sent with another is refused.

use std::collections::VecDeque;
use std::future::Future;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use cm_chat_proto::limits::{KEPT_KEYS, KEY_LIFETIME_SECONDS};
use cm_remote::api::ApiError;
use tokio::sync::OnceCell;
use tokio::time::Instant;

const LIFETIME: Duration = Duration::from_secs(KEY_LIFETIME_SECONDS);

pub(crate) struct KeptAnswers<K, T> {
    kept: Mutex<VecDeque<Kept<K, T>>>,
}

struct Kept<K, T> {
    key: K,
    /// What the request was about.
    of: Of,
    at: Instant,
    answer: Arc<OnceCell<T>>,
}

/// What a request asks, as a hash.
pub(crate) type Of = [u8; 32];

impl<K, T> Default for KeptAnswers<K, T> {
    fn default() -> Self {
        Self {
            kept: Mutex::new(VecDeque::new()),
        }
    }
}

impl<K: PartialEq, T: Clone + Send + Sync + 'static> KeptAnswers<K, T> {
    /// The answer kept for `key`, or what `work` answers, kept when it is not a refusal.
    /// `work` runs only when nothing is kept.
    pub(crate) async fn answer<W>(&self, key: K, work: W) -> Result<T, ApiError>
    where
        W: Future<Output = Result<T, ApiError>> + Send + 'static,
    {
        self.answer_of(key, Of::default(), work).await
    }

    /// [`Self::answer`] to a request about `of`; refused when `key` got an answer about another.
    pub(crate) async fn answer_of<W>(&self, key: K, of: Of, work: W) -> Result<T, ApiError>
    where
        W: Future<Output = Result<T, ApiError>> + Send + 'static,
    {
        let cell = self
            .cell(key, of, Instant::now())
            .ok_or_else(another_request)?;
        let task = tokio::spawn(async move { cell.get_or_try_init(|| work).await.cloned() });
        task.await.unwrap_or(Err(ApiError::Internal))
    }

    /// `None` where `key` is another request's.
    fn cell(&self, key: K, of: Of, now: Instant) -> Option<Arc<OnceCell<T>>> {
        // Plain values; whole after any panic.
        let mut kept = self.kept.lock().unwrap_or_else(PoisonError::into_inner);
        while kept
            .front()
            .is_some_and(|old| now.saturating_duration_since(old.at) >= LIFETIME)
        {
            kept.pop_front();
        }
        if let Some(found) = kept.iter_mut().find(|kept| kept.key == key) {
            if found.of != of {
                if found.answer.initialized() {
                    return None;
                }
                // Nothing came of the first, as far as is known.
                found.of = of;
                found.answer = Arc::default();
            }
            return Some(Arc::clone(&found.answer));
        }
        if kept.len() >= KEPT_KEYS {
            kept.pop_front();
        }
        let answer = Arc::new(OnceCell::new());
        kept.push_back(Kept {
            key,
            of,
            at: now,
            answer: Arc::clone(&answer),
        });
        Some(answer)
    }
}

/// The key was sent with something else before.
pub(crate) fn another_request() -> ApiError {
    ApiError::Invalid {
        field: "key".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    fn counted(
        done: &Arc<AtomicUsize>,
        answer: u32,
    ) -> impl Future<Output = Result<u32, ApiError>> + Send + 'static {
        let done = Arc::clone(done);
        async move {
            done.fetch_add(1, Ordering::SeqCst);
            Ok(answer)
        }
    }

    #[tokio::test]
    async fn a_key_sent_again_gets_the_first_answer_and_does_nothing_twice() {
        let kept = KeptAnswers::<&str, u32>::default();
        let done = Arc::new(AtomicUsize::new(0));
        assert_eq!(kept.answer("k1", counted(&done, 7)).await, Ok(7));
        assert_eq!(kept.answer("k1", counted(&done, 8)).await, Ok(7));
        assert_eq!(kept.answer("k2", counted(&done, 9)).await, Ok(9));
        assert_eq!(done.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_refusal_is_not_kept() {
        let kept = KeptAnswers::<&str, u32>::default();
        let refused = kept.answer("k", async { Err(ApiError::Internal) }).await;
        assert_eq!(refused, Err(ApiError::Internal));
        assert_eq!(kept.answer("k", async { Ok(3) }).await, Ok(3));
    }

    #[tokio::test]
    async fn a_key_is_one_requests_alone() {
        let kept = KeptAnswers::<&str, u32>::default();
        let refused = kept.answer_of("k", [1; 32], async { Err(ApiError::Internal) });
        assert_eq!(refused.await, Err(ApiError::Internal));
        let other = kept.answer_of("k", [2; 32], async { Ok(2) });
        assert_eq!(other.await, Ok(2), "nothing came of the first");
        let first = kept.answer_of("k", [1; 32], async { Ok(1) });
        assert_eq!(first.await, Err(another_request()));
        let again = kept.answer_of("k", [2; 32], async { Ok(3) });
        assert_eq!(again.await, Ok(2));
    }

    #[tokio::test]
    async fn the_same_request_twice_at_once_waits_for_the_first() {
        let kept = Arc::new(KeptAnswers::<&str, u32>::default());
        let done = Arc::new(AtomicUsize::new(0));
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let slow = {
            let done = Arc::clone(&done);
            async move {
                done.fetch_add(1, Ordering::SeqCst);
                let _ = wait.await;
                Ok(1)
            }
        };
        let first = {
            let kept = Arc::clone(&kept);
            tokio::spawn(async move { kept.answer("k", slow).await })
        };
        while done.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        let second = {
            let (kept, done) = (Arc::clone(&kept), Arc::clone(&done));
            tokio::spawn(async move { kept.answer("k", counted(&done, 2)).await })
        };
        tokio::task::yield_now().await;
        let _ = go.send(());
        assert_eq!(first.await.unwrap(), Ok(1));
        assert_eq!(second.await.unwrap(), Ok(1));
        assert_eq!(done.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn an_answer_lost_with_its_session_is_kept_for_the_resend() {
        let kept = Arc::new(KeptAnswers::<&str, u32>::default());
        let done = Arc::new(AtomicUsize::new(0));
        let (go, wait) = tokio::sync::oneshot::channel::<()>();
        let slow = {
            let done = Arc::clone(&done);
            async move {
                done.fetch_add(1, Ordering::SeqCst);
                let _ = wait.await;
                Ok(1)
            }
        };
        let session = {
            let kept = Arc::clone(&kept);
            tokio::spawn(async move { kept.answer("k", slow).await })
        };
        while done.load(Ordering::SeqCst) == 0 {
            tokio::task::yield_now().await;
        }
        session.abort();
        let _ = go.send(());
        assert_eq!(kept.answer("k", counted(&done, 2)).await, Ok(1));
        assert_eq!(done.load(Ordering::SeqCst), 1, "done once");
    }

    #[tokio::test(start_paused = true)]
    async fn a_key_is_kept_an_hour_and_the_oldest_make_room() {
        let kept = KeptAnswers::<usize, usize>::default();
        assert_eq!(kept.answer(0, async { Ok(0) }).await, Ok(0));
        tokio::time::advance(LIFETIME).await;
        assert_eq!(kept.answer(0, async { Ok(1) }).await, Ok(1), "an hour on");
        for key in 1..=KEPT_KEYS {
            assert_eq!(kept.answer(key, async move { Ok(key) }).await, Ok(key));
        }
        assert_eq!(
            kept.answer(0, async { Ok(2) }).await,
            Ok(2),
            "the oldest made room"
        );
        assert_eq!(kept.answer(KEPT_KEYS, async { Ok(0) }).await, Ok(KEPT_KEYS));
    }
}
