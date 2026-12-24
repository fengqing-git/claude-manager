//! Looking at paths outside shared folders on another thread. They may be on a network drive
//! that no longer answers, and a look at one then does not come back, for minutes or at all:
//! only that look is given up, and nothing the guard holds waits for it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

/// How long one look may take.
const PATIENCE: Duration = Duration::from_secs(2);
/// The same once one did not come back: the others may be on the same drive.
const LESS_PATIENCE: Duration = Duration::from_millis(200);

/// Looks at things, each known by a key.
#[derive(Debug)]
pub(crate) struct Aside<K> {
    patience: Duration,
    /// Looks given up, with the thread each one keeps until it comes back.
    given_up: Mutex<Vec<(K, JoinHandle<()>)>>,
}

impl<K> Default for Aside<K> {
    fn default() -> Self {
        Self {
            patience: PATIENCE,
            given_up: Mutex::default(),
        }
    }
}

impl<K: Clone + PartialEq> Aside<K> {
    #[cfg(test)]
    pub(crate) fn with_patience(patience: Duration) -> Self {
        Self {
            patience,
            ..Self::default()
        }
    }

    /// `look` at one thing; `None` when it does not come back in time.
    pub(crate) fn one<R: Send + 'static>(
        &self,
        key: K,
        look: impl Fn() -> R + Clone + Send + 'static,
    ) -> Option<R> {
        self.each(vec![(key, ())], move |()| look(), &AtomicBool::new(false))
            .pop()
            .map(|(_, seen)| seen)
    }

    /// `look` at each of `items` in turn, until `stop`. What does not come back in time is left
    /// out, and is not looked at again until it did.
    pub(crate) fn each<T, R>(
        &self,
        items: Vec<(K, T)>,
        look: impl Fn(&T) -> R + Clone + Send + 'static,
        stop: &AtomicBool,
    ) -> Vec<(K, R)>
    where
        T: Send + Sync + 'static,
        R: Send + 'static,
    {
        let (keys, items): (Vec<K>, Vec<T>) = items
            .into_iter()
            .filter(|(key, _)| !self.is_given_up(key))
            .unzip();
        let items = Arc::new(items);
        let mut patience = self.patience;
        let mut seen = Vec::with_capacity(keys.len());
        let mut next = 0;
        while next < keys.len() && !stop.load(Ordering::Relaxed) {
            let Some((answers, worker)) = start(Arc::clone(&items), next, look.clone()) else {
                break;
            };
            while next < keys.len() && !stop.load(Ordering::Relaxed) {
                match answers.recv_timeout(patience) {
                    Ok(answer) => seen.push((keys[next].clone(), answer)),
                    Err(RecvTimeoutError::Timeout) => {
                        self.give_up(keys[next].clone(), worker);
                        patience = patience.min(LESS_PATIENCE);
                        next += 1;
                        break;
                    }
                    // The look failed instead of coming back.
                    Err(RecvTimeoutError::Disconnected) => {
                        next += 1;
                        break;
                    }
                }
                next += 1;
            }
        }
        seen
    }

    fn give_up(&self, key: K, worker: JoinHandle<()>) {
        self.given_up
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((key, worker));
    }

    fn is_given_up(&self, key: &K) -> bool {
        let mut given_up = self.given_up.lock().unwrap_or_else(PoisonError::into_inner);
        given_up.retain(|(_, worker)| !worker.is_finished());
        given_up.iter().any(|(given, _)| given == key)
    }
}

/// Starts a thread that looks at `items` from `from` on, for as long as the answers are waited
/// for.
fn start<T, R>(
    items: Arc<Vec<T>>,
    from: usize,
    look: impl Fn(&T) -> R + Send + 'static,
) -> Option<(Receiver<R>, JoinHandle<()>)>
where
    T: Send + Sync + 'static,
    R: Send + 'static,
{
    let (answer, answers) = channel();
    let worker = thread::Builder::new()
        .name("cm-gitguard-look".to_owned())
        .spawn(move || {
            for item in &items[from..] {
                if answer.send(look(item)).is_err() {
                    return;
                }
            }
        });
    match worker {
        Ok(worker) => Some((answers, worker)),
        Err(error) => {
            tracing::warn!(%error, "could not look at git files outside shared folders");
            None
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use std::sync::Condvar;
    use std::sync::atomic::AtomicUsize;
    use std::time::Instant;

    use super::*;

    /// A drive that answers only while it is there.
    #[derive(Default)]
    struct Drive {
        is_there: Mutex<bool>,
        changed: Condvar,
        looks: AtomicUsize,
    }

    impl Drive {
        fn look(&self) {
            self.looks.fetch_add(1, Ordering::SeqCst);
            let is_there = self.is_there.lock().unwrap();
            let _is_there = self.changed.wait_while(is_there, |there| !*there).unwrap();
        }

        fn come_back(&self) {
            *self.is_there.lock().unwrap() = true;
            self.changed.notify_all();
        }
    }

    #[test]
    fn a_look_that_does_not_come_back_holds_up_no_other() {
        let drive = Arc::new(Drive::default());
        let aside = Aside::with_patience(Duration::from_millis(300));
        let items = || vec![("here", 1), ("away", 0), ("there", 3), ("away too", 0)];
        let on_drive = Arc::clone(&drive);
        let look = move |item: &i32| {
            if *item == 0 {
                on_drive.look();
            }
            *item
        };
        let stop = AtomicBool::new(false);
        let answered = [("here", 1), ("there", 3)];

        assert_eq!(aside.each(items(), look.clone(), &stop), answered);
        assert_eq!(drive.looks.load(Ordering::SeqCst), 2);
        // Those still out are not looked at again, nor waited for.
        assert_eq!(aside.each(items(), look.clone(), &stop), answered);
        assert_eq!(drive.looks.load(Ordering::SeqCst), 2);

        drive.come_back();
        let all = [("here", 1), ("away", 0), ("there", 3), ("away too", 0)];
        let started = Instant::now();
        while aside.each(items(), look.clone(), &stop) != all {
            assert!(started.elapsed() < Duration::from_secs(60), "never again");
            thread::sleep(Duration::from_millis(20));
        }
    }

    #[test]
    fn a_look_that_fails_is_left_out() {
        let aside = Aside::default();
        let look = |item: &i32| {
            assert!(*item != 2, "as a test wants it");
            *item
        };
        let seen = aside.each(
            vec![('a', 1), ('b', 2), ('c', 3)],
            look,
            &AtomicBool::new(false),
        );
        assert_eq!(seen, [('a', 1), ('c', 3)]);
    }
}
