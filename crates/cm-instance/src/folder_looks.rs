//! One look at a folder at a time. On a network volume that went away a look can hang for good,
//! and a thread with it: however many accounts ask about a folder, and however often, only one
//! thread waits there.
//!
//! An answer goes to everybody who still waits for it. One that comes after they all gave up is
//! kept for a moment for whoever asks next, so that a folder which is only slow gets through in
//! the end. Nothing else is remembered: after an answer, the next one who asks has the folder
//! looked at again.

use std::collections::HashMap;
use std::hash::Hash;
use std::io;
use std::time::{Duration, Instant};

use parking_lot::Mutex;
use tokio::sync::oneshot;

use crate::error::chain;
use crate::project_path::Rejection;

/// How long an answer that came too late for everybody is worth taking.
const KEPT_FOR: Duration = Duration::from_secs(15);

type Look<K, R> = Box<dyn Fn(&K) -> Result<R, Rejection> + Send + Sync>;

/// The looks of one kind, by what they look at. For a `static`: every account shares them.
pub(crate) struct Looks<K, R> {
    look: Look<K, R>,
    entries: Mutex<HashMap<K, Entry<R>>>,
}

enum Entry<R> {
    /// The look runs, and these wait for it; a closed one belongs to somebody who gave up.
    Running(Vec<oneshot::Sender<Found<R>>>),
    Kept(Found<R>),
}

/// What a look found, and when.
struct Found<R> {
    answer: Result<R, Rejection>,
    at: Instant,
}

/// An answer on its way. Dropping it gives up on the answer, not on the look.
pub(crate) struct Waiting<R>(oneshot::Receiver<Found<R>>);

impl<K, R> Looks<K, R>
where
    K: Clone + Eq + Hash + Send + 'static,
    R: Clone + Send + 'static,
{
    /// `look` may block for as long as it likes.
    pub(crate) fn new(look: impl Fn(&K) -> Result<R, Rejection> + Send + Sync + 'static) -> Self {
        Self {
            look: Box::new(look),
            entries: Mutex::default(),
        }
    }

    /// Takes the answer nobody waited for, joins the look that is running, or starts one.
    pub(crate) fn begin(&'static self, key: K) -> Waiting<R> {
        let (sender, receiver) = oneshot::channel();
        let waiting = Waiting(receiver);
        let mut entries = self.entries.lock();
        match entries.remove(&key) {
            Some(Entry::Running(mut senders)) => {
                senders.retain(|sender| !sender.is_closed());
                senders.push(sender);
                entries.insert(key, Entry::Running(senders));
                return waiting;
            }
            Some(Entry::Kept(found)) if found.at.elapsed() <= KEPT_FOR => {
                let _ = sender.send(found);
                return waiting;
            }
            _ => {}
        }
        entries.insert(key.clone(), Entry::Running(vec![sender]));
        drop(entries);
        let running = Running {
            looks: self,
            key: Some(key.clone()),
        };
        tokio::task::spawn_blocking(move || {
            let answer = (self.look)(&key);
            running.finish(answer);
        });
        waiting
    }

    /// Whether the look finds what `is_right` accepts. Such an answer is left for whoever asks
    /// next, so that a folder which always takes longer than anybody waits gets through.
    pub(crate) async fn peek(
        &'static self,
        key: K,
        deadline: tokio::time::Instant,
        is_right: impl FnOnce(&R) -> bool,
    ) -> bool {
        let Ok(found) = self.begin(key.clone()).found(deadline).await else {
            return false;
        };
        let is_good = found.answer.as_ref().is_ok_and(is_right);
        if is_good {
            self.entries.lock().entry(key).or_insert(Entry::Kept(found));
        }
        is_good
    }

    /// Drops an answer kept for the next one who asks, for whom only how things are now counts.
    pub(crate) fn forget(&self, key: &K) {
        let mut entries = self.entries.lock();
        if matches!(entries.get(key), Some(Entry::Kept(_))) {
            entries.remove(key);
        }
    }
}

impl<R> Waiting<R> {
    /// The answer, or [`Rejection::Unresponsive`] when there is none by `deadline`.
    pub(crate) async fn until(self, deadline: tokio::time::Instant) -> Result<R, Rejection> {
        self.found(deadline).await?.answer
    }

    async fn found(self, deadline: tokio::time::Instant) -> Result<Found<R>, Rejection> {
        match tokio::time::timeout_at(deadline, self.0).await {
            Ok(Ok(found)) => Ok(found),
            Ok(Err(_)) => Err(Rejection::Unavailable(io::Error::other(
                "the look at the folder broke off",
            ))),
            Err(_) => Err(Rejection::Unresponsive),
        }
    }
}

/// A look under way. One that ends without an answer (it panicked, or never got to run) leaves
/// nothing behind, and whoever waits learns of it.
struct Running<K, R>
where
    K: Eq + Hash + 'static,
    R: 'static,
{
    looks: &'static Looks<K, R>,
    /// Taken once there is an answer.
    key: Option<K>,
}

impl<K, R> Running<K, R>
where
    K: Eq + Hash + 'static,
    R: Clone + 'static,
{
    fn finish(mut self, answer: Result<R, Rejection>) {
        let found = Found {
            answer,
            at: Instant::now(),
        };
        let Some(key) = self.key.take() else {
            return;
        };
        let mut entries = self.looks.entries.lock();
        let Some(Entry::Running(senders)) = entries.remove(&key) else {
            return;
        };
        let mut is_taken = false;
        for sender in senders {
            is_taken |= sender.send(found.copy()).is_ok();
        }
        if !is_taken {
            entries.insert(key, Entry::Kept(found));
        }
    }
}

impl<K, R> Drop for Running<K, R>
where
    K: Eq + Hash + 'static,
    R: 'static,
{
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            self.looks.entries.lock().remove(&key);
        }
    }
}

impl<R: Clone> Found<R> {
    fn copy(&self) -> Self {
        Self {
            answer: self.answer.as_ref().cloned().map_err(copy),
            at: self.at,
        }
    }
}

/// A copy for each of those who wait. `io::Error` cannot be cloned: the copy keeps its kind, the
/// system's code when there is one, and what it and its causes say.
fn copy(rejection: &Rejection) -> Rejection {
    match rejection {
        Rejection::NotUtf8 => Rejection::NotUtf8,
        Rejection::ControlCharacter => Rejection::ControlCharacter,
        Rejection::Relative => Rejection::Relative,
        Rejection::Unavailable(error) => Rejection::Unavailable(match error.raw_os_error() {
            Some(code) => io::Error::from_raw_os_error(code),
            None => io::Error::new(error.kind(), chain(error)),
        }),
        Rejection::NoLinuxPath => Rejection::NoLinuxPath,
        Rejection::Protected => Rejection::Protected,
        Rejection::NeedsRestart => Rejection::NeedsRestart,
        Rejection::CoversLinux(path) => Rejection::CoversLinux(path.clone()),
        Rejection::Changed => Rejection::Changed,
        Rejection::Replaced => Rejection::Replaced,
        Rejection::Unresponsive => Rejection::Unresponsive,
        Rejection::Overlaps(path) => Rejection::Overlaps(path.clone()),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Barrier};

    use super::*;

    #[derive(Debug, thiserror::Error)]
    #[error("asking the volume")]
    struct Asking(#[source] io::Error);

    fn after(limit: Duration) -> tokio::time::Instant {
        tokio::time::Instant::now() + limit
    }

    fn soon() -> tokio::time::Instant {
        after(Duration::from_secs(10))
    }

    fn at_once() -> tokio::time::Instant {
        after(Duration::from_millis(20))
    }

    /// Looks that count how many began and answer with their key; `gate` holds each of them.
    struct Counted {
        looks: &'static Looks<u32, u32>,
        began: Arc<AtomicUsize>,
    }

    impl Counted {
        fn new(gate: Option<Arc<Barrier>>) -> Self {
            let began = Arc::new(AtomicUsize::new(0));
            let count = Arc::clone(&began);
            let looks = Looks::new(move |key: &u32| {
                count.fetch_add(1, Ordering::SeqCst);
                if let Some(gate) = &gate {
                    gate.wait();
                }
                Ok(*key)
            });
            Self {
                looks: Box::leak(Box::new(looks)),
                began,
            }
        }

        fn began(&self) -> usize {
            self.began.load(Ordering::SeqCst)
        }

        fn is_kept(&self, key: u32) -> bool {
            matches!(self.looks.entries.lock().get(&key), Some(Entry::Kept(_)))
        }

        async fn until_kept(&self, key: u32) {
            while !self.is_kept(key) {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    }

    #[tokio::test]
    async fn a_folder_that_does_not_answer_is_given_up_on() {
        let gate = Arc::new(Barrier::new(2));
        let counted = Counted::new(Some(Arc::clone(&gate)));
        let started = Instant::now();
        let answer = counted.looks.begin(1).until(at_once()).await;
        assert!(matches!(answer, Err(Rejection::Unresponsive)));
        assert!(started.elapsed() < Duration::from_secs(5));
        gate.wait();
    }

    #[tokio::test]
    async fn everybody_who_asks_shares_the_look_that_runs() {
        let gate = Arc::new(Barrier::new(2));
        let counted = Counted::new(Some(Arc::clone(&gate)));
        for _ in 0..5 {
            let answer = counted.looks.begin(1).until(at_once()).await;
            assert!(matches!(answer, Err(Rejection::Unresponsive)));
        }
        let waiting: Vec<_> = (0..20).map(|_| counted.looks.begin(1)).collect();
        gate.wait();
        for waiting in waiting {
            assert_eq!(waiting.until(soon()).await.unwrap(), 1);
        }
        assert_eq!(counted.began(), 1);
        assert!(!counted.is_kept(1), "somebody got the answer");
    }

    #[tokio::test]
    async fn an_answer_that_came_too_late_goes_to_the_next_one_who_asks() {
        let gate = Arc::new(Barrier::new(2));
        let counted = Counted::new(Some(Arc::clone(&gate)));
        let given_up = counted.looks.begin(1).until(at_once()).await;
        assert!(matches!(given_up, Err(Rejection::Unresponsive)));
        gate.wait();
        counted.until_kept(1).await;
        assert_eq!(counted.looks.begin(1).until(at_once()).await.unwrap(), 1);
        assert_eq!(counted.began(), 1);

        // Only to that one.
        let again = counted.looks.begin(1);
        gate.wait();
        assert_eq!(again.until(soon()).await.unwrap(), 1);
        assert_eq!(counted.began(), 2);
    }

    #[tokio::test]
    async fn an_old_answer_is_not_taken() {
        let counted = Counted::new(None);
        assert!(counted.looks.peek(1, soon(), |_| true).await);
        if let Some(Entry::Kept(found)) = counted.looks.entries.lock().get_mut(&1) {
            found.at -= KEPT_FOR + Duration::from_secs(1);
        }
        assert_eq!(counted.looks.begin(1).until(soon()).await.unwrap(), 1);
        assert_eq!(counted.began(), 2);

        assert!(counted.looks.peek(1, soon(), |_| true).await);
        counted.looks.forget(&1);
        assert!(!counted.is_kept(1));
        assert_eq!(counted.began(), 3);
    }

    #[tokio::test]
    async fn after_an_answer_the_folder_is_looked_at_again() {
        let counted = Counted::new(None);
        for looks in 1..=3 {
            assert_eq!(counted.looks.begin(1).until(soon()).await.unwrap(), 1);
            assert_eq!(counted.began(), looks);
        }
    }

    #[tokio::test]
    async fn a_peek_leaves_only_what_it_accepts() {
        let counted = Counted::new(None);
        assert!(!counted.looks.peek(1, soon(), |_| false).await);
        assert!(!counted.is_kept(1));
        // However often: the answer gets no younger, and goes to the one who really asks.
        for _ in 0..3 {
            assert!(counted.looks.peek(1, soon(), |found| *found == 1).await);
        }
        assert_eq!(counted.looks.begin(1).until(soon()).await.unwrap(), 1);
        assert_eq!(counted.began(), 2);
        assert!(!counted.is_kept(1));
    }

    #[tokio::test]
    async fn a_look_that_breaks_off_leaves_nothing_behind() {
        let looks: &'static Looks<u32, u32> = Box::leak(Box::new(Looks::new(|key: &u32| {
            assert_ne!(*key, 0, "as a bug would");
            Ok(*key)
        })));
        let answer = looks.begin(0).until(soon()).await;
        assert!(matches!(answer, Err(Rejection::Unavailable(_))));
        assert!(looks.entries.lock().is_empty());
        assert_eq!(looks.begin(1).until(soon()).await.unwrap(), 1);
    }

    #[test]
    fn a_copy_of_a_refusal_says_the_same() {
        let wrapped = Asking(io::Error::other("it went away"));
        for original in [
            Rejection::Unavailable(io::Error::from_raw_os_error(2)),
            Rejection::Unavailable(io::Error::new(io::ErrorKind::TimedOut, wrapped)),
            Rejection::CoversLinux("/usr".into()),
            Rejection::Overlaps("/work".into()),
            Rejection::Unresponsive,
        ] {
            let copy = copy(&original);
            assert_eq!(chain(&copy), chain(&original));
            if let (Rejection::Unavailable(copy), Rejection::Unavailable(original)) =
                (&copy, &original)
            {
                assert_eq!(copy.kind(), original.kind());
                assert_eq!(copy.raw_os_error(), original.raw_os_error());
            }
        }
    }
}
